use std::io::ErrorKind;
use std::path::PathBuf;

use crate::error::AppError;

use super::model::ProfilePictureFileType;

#[derive(Clone)]
pub(crate) struct FsProfilePictureStorage {
    root_dir: PathBuf,
    legacy_dir: PathBuf,
}

impl FsProfilePictureStorage {
    pub fn new(root_dir: String, legacy_dir: String) -> Self {
        Self {
            root_dir: PathBuf::from(root_dir),
            legacy_dir: PathBuf::from(legacy_dir),
        }
    }

    fn path(&self, file_key: &str, content_type: &str, legacy: bool) -> Result<PathBuf, AppError> {
        if file_key.is_empty()
            || !file_key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(AppError::database("invalid profile picture file key"));
        }
        let file_type = ProfilePictureFileType::from_mime(content_type)
            .ok_or_else(|| AppError::database("unsupported profile picture content type"))?;
        if legacy {
            Ok(self
                .legacy_dir
                .join(format!("{file_key}{}", file_type.extension())))
        } else {
            Ok(self
                .root_dir
                .join(format!("{file_key}{}", file_type.extension())))
        }
    }

    pub fn write(&self, file_key: &str, content_type: &str, bytes: &[u8]) -> Result<(), AppError> {
        let path = self.path(file_key, content_type, false)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::internal_from_err("profile_picture.storage.create_dir_all", e)
            })?;
        }
        std::fs::write(path, bytes)
            .map_err(|e| AppError::internal_from_err("profile_picture.storage.write", e))
    }

    pub fn read(
        &self,
        file_key: &str,
        content_type: &str,
        legacy: bool,
    ) -> Result<Vec<u8>, AppError> {
        let path = self.path(file_key, content_type, legacy)?;
        std::fs::read(path)
            .map_err(|e| AppError::internal_from_err("profile_picture.storage.read", e))
    }

    pub fn delete(&self, file_key: &str, content_type: &str, legacy: bool) {
        let Ok(path) = self.path(file_key, content_type, legacy) else {
            return;
        };
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                path = %path.display(),
                error = %error,
                "failed to delete profile picture file"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_files_are_read_from_blob_dir_and_new_files_use_profile_dir() {
        let legacy_dir = tempfile::tempdir().expect("legacy blob directory");
        let profile_dir = tempfile::tempdir().expect("profile picture directory");
        let legacy_bytes = b"legacy-picture";
        std::fs::write(legacy_dir.path().join("old-avatar.jpeg"), legacy_bytes)
            .expect("write legacy picture");
        let storage = FsProfilePictureStorage::new(
            profile_dir.path().to_string_lossy().into_owned(),
            legacy_dir.path().to_string_lossy().into_owned(),
        );

        let read = storage
            .read("old-avatar", "image/jpeg", true)
            .expect("read legacy picture");
        assert_eq!(read, legacy_bytes);

        storage
            .write("new-avatar", "image/png", b"new-picture")
            .expect("write new picture");
        assert_eq!(
            std::fs::read(profile_dir.path().join("new-avatar.png")).expect("new file"),
            b"new-picture"
        );
        assert!(!legacy_dir.path().join("new-avatar.png").exists());
    }
}
