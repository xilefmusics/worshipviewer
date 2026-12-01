use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use actix_files::NamedFile;

use shared::blob::{Blob, FileType};

use crate::error::AppError;

/// Abstracts blob file I/O. Enables mocking in tests.
pub trait BlobStorage: Send + Sync {
    fn write_blob_file(&self, blob: &Blob) -> Result<(), AppError>;
    fn write_blob_bytes(&self, blob: &Blob, data: &[u8]) -> Result<(), AppError>;
    fn delete_blob_file(&self, blob: &Blob);
    fn open_blob_data_file(&self, blob: &Blob) -> Result<NamedFile, AppError>;
}

/// Production filesystem-backed blob storage.
#[derive(Clone)]
pub struct FsBlobStorage {
    blob_dir: String,
}

impl FsBlobStorage {
    pub fn new(blob_dir: String) -> Result<Self, AppError> {
        std::fs::create_dir_all(&blob_dir)
            .map_err(|e| AppError::internal_from_err("blob.storage.create_dir_all", e))?;
        Ok(Self { blob_dir })
    }

    fn file_path(&self, blob: &Blob) -> Result<PathBuf, AppError> {
        if blob.id.is_empty() {
            return Err(AppError::Internal("blob has no id".into()));
        }

        // Blob ids come from database record keys. Keep them as a single safe
        // filename component before using them in any filesystem operation.
        if blob.id.contains("..") || blob.id.contains('/') || blob.id.contains('\\') {
            return Err(AppError::Internal("blob has invalid id for storage".into()));
        }

        if !blob
            .id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(AppError::Internal("blob has invalid id for storage".into()));
        }

        let extension = match &blob.file_type {
            FileType::PNG => "png",
            FileType::JPEG => "jpeg",
            FileType::SVG => "svg",
        };
        let directory = Path::new(&self.blob_dir);
        let path = directory.join(&blob.id).with_extension(extension);
        if path.parent() != Some(directory) {
            return Err(AppError::Internal("invalid blob storage path".into()));
        }
        Ok(path)
    }
}

impl BlobStorage for FsBlobStorage {
    fn write_blob_file(&self, blob: &Blob) -> Result<(), AppError> {
        self.write_blob_bytes(blob, &[])
    }

    fn write_blob_bytes(&self, blob: &Blob, data: &[u8]) -> Result<(), AppError> {
        let path = self.file_path(blob)?;
        std::fs::write(&path, data)
            .map_err(|e| AppError::internal_from_err("blob.storage.write", e))
    }

    fn delete_blob_file(&self, blob: &Blob) {
        let path = match self.file_path(blob) {
            Ok(path) => path,
            Err(err) => {
                tracing::warn!(blob_id = %blob.id, error = %err, "invalid blob path during delete");
                return;
            }
        };

        let directory = match Path::new(&self.blob_dir).canonicalize() {
            Ok(directory) => directory,
            Err(err) => {
                tracing::warn!(error = %err, "failed to resolve blob storage directory during delete");
                return;
            }
        };
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                tracing::debug!(
                    blob_id = %blob.id,
                    path = %path.display(),
                    "blob file already absent during delete"
                );
                return;
            }
            Err(err) => {
                tracing::warn!(
                    blob_id = %blob.id,
                    path = %path.display(),
                    error = %err,
                    "failed to resolve blob file during delete"
                );
                return;
            }
        };
        if !path.starts_with(&directory) {
            tracing::warn!(
                blob_id = %blob.id,
                path = %path.display(),
                "resolved blob path is outside storage directory"
            );
            return;
        }

        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {
                tracing::debug!(
                    blob_id = %blob.id,
                    path = %path.display(),
                    "blob file already absent during delete"
                );
            }
            Err(err) => {
                tracing::warn!(
                    blob_id = %blob.id,
                    path = %path.display(),
                    error = %err,
                    "failed to delete blob file"
                );
            }
        }
    }

    fn open_blob_data_file(&self, blob: &Blob) -> Result<NamedFile, AppError> {
        let path = self.file_path(blob)?;
        NamedFile::open(path).map_err(|err| AppError::internal_from_err("blob.storage.open", err))
    }
}

#[cfg(test)]
mod tests {
    use shared::blob::FileType;

    use super::{BlobStorage, FsBlobStorage};
    use crate::error::AppError;
    use shared::blob::Blob;

    fn blob(id: &str, file_type: FileType) -> Blob {
        Blob {
            id: id.into(),
            owner: "team_test".into(),
            file_type,
            width: 1,
            height: 1,
            ocr: String::new(),
        }
    }

    #[test]
    fn valid_blob_ids_write_open_and_delete_files_for_supported_types() {
        let temp_dir = tempfile::tempdir().expect("tempdir");
        let blob_dir = temp_dir.path().join("blobs");
        let storage = FsBlobStorage::new(blob_dir.to_string_lossy().into_owned())
            .expect("initialize blob storage");
        assert!(blob_dir.is_dir());
        let blobs = [
            (blob("png_123-x", FileType::PNG), "png_123-x.png"),
            (blob("jpeg_123-x", FileType::JPEG), "jpeg_123-x.jpeg"),
            (blob("svg_123-x", FileType::SVG), "svg_123-x.svg"),
        ];

        for (blob, expected_name) in &blobs {
            storage
                .write_blob_bytes(blob, b"blob bytes")
                .expect("write valid blob");
            let expected_path = blob_dir.join(expected_name);
            assert!(expected_path.is_file());
            let opened = storage.open_blob_data_file(blob).expect("open valid blob");
            assert_eq!(opened.path(), expected_path.as_path());
        }

        for (blob, expected_name) in &blobs {
            storage.delete_blob_file(blob);
            assert!(!blob_dir.join(expected_name).exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn delete_does_not_follow_symlinks_outside_storage_directory() {
        let temp_dir = tempfile::tempdir().expect("tempdir");
        let blob_dir = temp_dir.path().join("blobs");
        std::fs::create_dir_all(&blob_dir).expect("create blob directory");
        let outside_path = temp_dir.path().join("outside.png");
        std::fs::write(&outside_path, b"keep me").expect("write sentinel");
        let blob_path = blob_dir.join("png_123.png");
        std::os::unix::fs::symlink(&outside_path, &blob_path).expect("create symlink");
        let storage = FsBlobStorage::new(blob_dir.to_string_lossy().into_owned())
            .expect("initialize blob storage");

        storage.delete_blob_file(&blob("png_123", FileType::PNG));

        assert!(outside_path.is_file());
        assert!(blob_path.exists());
    }

    #[test]
    fn unsafe_blob_ids_cannot_access_paths_outside_storage_directory() {
        let temp_dir = tempfile::tempdir().expect("tempdir");
        let blob_dir = temp_dir.path().join("blobs");
        std::fs::create_dir_all(&blob_dir).expect("create blob directory");
        let outside_path = temp_dir.path().join("outside.png");
        std::fs::write(&outside_path, b"keep me").expect("write sentinel");
        let storage = FsBlobStorage::new(blob_dir.to_string_lossy().into_owned())
            .expect("initialize blob storage");

        for id in [
            "../outside",
            "/tmp/outside",
            "subdir/name",
            r"..\outside",
            r"C:\outside",
        ] {
            let blob = blob(id, FileType::PNG);
            assert!(matches!(
                storage.write_blob_bytes(&blob, b"overwrite"),
                Err(AppError::Internal(_))
            ));
            assert!(matches!(
                storage.open_blob_data_file(&blob),
                Err(AppError::Internal(_))
            ));
            storage.delete_blob_file(&blob);
            assert_eq!(std::fs::read(&outside_path).unwrap(), b"keep me");
        }

        assert_eq!(std::fs::read_dir(&blob_dir).unwrap().count(), 0);
        assert!(outside_path.is_file());
    }
}
