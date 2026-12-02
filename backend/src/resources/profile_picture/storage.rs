use std::io::ErrorKind;
use std::path::PathBuf;

use crate::error::AppError;

use super::model::ProfilePictureFileType;

#[derive(Clone)]
pub(crate) struct FsProfilePictureStorage {
    root_dir: PathBuf,
}

impl FsProfilePictureStorage {
    pub fn new(root_dir: String) -> Self {
        Self {
            root_dir: PathBuf::from(root_dir),
        }
    }

    fn path(&self, file_key: &str, content_type: &str) -> Result<PathBuf, AppError> {
        if file_key.is_empty()
            || file_key.contains("..")
            || file_key.contains('/')
            || file_key.contains('\\')
            || !file_key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(AppError::database("invalid profile picture file key"));
        }
        let file_type = ProfilePictureFileType::from_mime(content_type)
            .ok_or_else(|| AppError::database("unsupported profile picture content type"))?;
        let directory = &self.root_dir;
        let path = directory.join(format!("{file_key}{}", file_type.extension()));
        if path.parent() != Some(directory.as_path()) {
            return Err(AppError::database(
                "profile picture path is outside storage directory",
            ));
        }
        Ok(path)
    }

    fn canonical_path(&self, path: PathBuf) -> Result<PathBuf, AppError> {
        let directory = &self.root_dir;
        let canonical_directory = directory.canonicalize().map_err(|error| {
            AppError::internal_from_err("profile_picture.storage.resolve_directory", error)
        })?;
        let canonical_path = path.canonicalize().map_err(|error| {
            AppError::internal_from_err("profile_picture.storage.resolve_file", error)
        })?;
        if !canonical_path.starts_with(&canonical_directory) {
            return Err(AppError::database(
                "profile picture path is outside storage directory",
            ));
        }
        Ok(canonical_path)
    }

    pub fn write(&self, file_key: &str, content_type: &str, bytes: &[u8]) -> Result<(), AppError> {
        let path = self.path(file_key, content_type)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::internal_from_err("profile_picture.storage.create_dir_all", e)
            })?;
        }
        std::fs::write(path, bytes)
            .map_err(|e| AppError::internal_from_err("profile_picture.storage.write", e))
    }

    pub fn read(&self, file_key: &str, content_type: &str) -> Result<Vec<u8>, AppError> {
        let path = self.path(file_key, content_type)?;
        let path = self.canonical_path(path)?;
        std::fs::read(path)
            .map_err(|e| AppError::internal_from_err("profile_picture.storage.read", e))
    }

    pub fn delete(&self, file_key: &str, content_type: &str) {
        let Ok(path) = self.path(file_key, content_type) else {
            return;
        };
        let directory = &self.root_dir;
        let canonical_directory = match directory.canonicalize() {
            Ok(directory) => directory,
            Err(error) => {
                tracing::warn!(error = %error, "failed to resolve profile picture directory during delete");
                return;
            }
        };
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(error) if error.kind() == ErrorKind::NotFound => return,
            Err(error) => {
                tracing::warn!(error = %error, "failed to resolve profile picture file during delete");
                return;
            }
        };
        if !path.starts_with(&canonical_directory) {
            tracing::warn!(
                path = %path.display(),
                "resolved profile picture path is outside storage directory"
            );
            return;
        }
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

    #[cfg(unix)]
    #[test]
    fn reads_and_deletes_do_not_follow_symlinks_outside_storage_directory() {
        let temp_dir = tempfile::tempdir().expect("tempdir");
        let profile_dir = temp_dir.path().join("profile-pictures");
        std::fs::create_dir_all(&profile_dir).expect("create profile picture directory");
        let outside_path = temp_dir.path().join("outside.png");
        std::fs::write(&outside_path, b"keep me").expect("write sentinel");
        let picture_path = profile_dir.join("avatar.png");
        std::os::unix::fs::symlink(&outside_path, &picture_path).expect("create symlink");
        let storage = FsProfilePictureStorage::new(profile_dir.to_string_lossy().into_owned());

        assert!(storage.read("avatar", "image/png").is_err());
        storage.delete("avatar", "image/png");

        assert_eq!(
            std::fs::read(&outside_path).expect("outside file"),
            b"keep me"
        );
        assert!(std::fs::symlink_metadata(picture_path).is_ok());
    }
}
