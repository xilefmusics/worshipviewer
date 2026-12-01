use std::sync::Arc;

use crate::database::Database;
use crate::error::AppError;

use super::model::{ProfilePicture, ProfilePictureFileType};
use super::repository::ProfilePictureRepository;
use super::storage::FsProfilePictureStorage;
use super::surreal_repo::SurrealProfilePictureRepo;

#[derive(Clone)]
pub(crate) struct ProfilePictureService<R, S> {
    repo: R,
    storage: S,
}

impl<R, S> ProfilePictureService<R, S> {
    pub fn new(repo: R, storage: S) -> Self {
        Self { repo, storage }
    }
}

impl<R: ProfilePictureRepository, S: ProfilePictureStorage> ProfilePictureService<R, S> {
    pub async fn has_oauth_picture_for_url(
        &self,
        user_id: &str,
        picture_url: &str,
    ) -> Result<bool, AppError> {
        self.repo
            .has_oauth_picture_for_url(user_id, picture_url)
            .await
    }

    pub async fn store_uploaded(
        &self,
        user_id: &str,
        file_type: ProfilePictureFileType,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        let current = self.repo.get_for_user(user_id).await?;
        let old_asset = current.as_ref().and_then(|r| r.uploaded_asset());
        let file_key = format!("profile-{}", uuid::Uuid::new_v4());
        self.storage.write(&file_key, file_type.mime(), bytes)?;

        if let Err(error) = self
            .repo
            .set_uploaded(user_id, &file_key, file_type.mime(), width, height)
            .await
        {
            self.storage.delete(&file_key, file_type.mime(), false);
            return Err(error);
        }

        if let Some(old) = old_asset {
            self.storage
                .delete(&old.file_key, &old.content_type, old.legacy);
        }
        Ok(())
    }

    pub async fn clear_uploaded(&self, user_id: &str) -> Result<(), AppError> {
        let current = self.repo.get_for_user(user_id).await?;
        let Some(current) = current else {
            return Ok(());
        };
        let old_asset = current.uploaded_asset();
        if old_asset.is_none() {
            return Ok(());
        }

        self.repo
            .clear_uploaded(user_id, current.oauth_asset().is_some())
            .await?;
        if let Some(old) = old_asset {
            self.storage
                .delete(&old.file_key, &old.content_type, old.legacy);
        }
        Ok(())
    }

    pub async fn store_oauth(
        &self,
        user_id: &str,
        picture_url: &str,
        file_type: ProfilePictureFileType,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        let current = self.repo.get_for_user(user_id).await?;
        let old_asset = current.as_ref().and_then(|r| r.oauth_asset());
        let file_key = format!("profile-{}", uuid::Uuid::new_v4());
        self.storage.write(&file_key, file_type.mime(), bytes)?;

        if let Err(error) = self
            .repo
            .set_oauth(
                user_id,
                picture_url,
                &file_key,
                file_type.mime(),
                width,
                height,
            )
            .await
        {
            self.storage.delete(&file_key, file_type.mime(), false);
            return Err(error);
        }

        if let Some(old) = old_asset {
            self.storage
                .delete(&old.file_key, &old.content_type, old.legacy);
        }
        Ok(())
    }

    pub async fn get_for_user(&self, user_id: &str) -> Result<ProfilePicture, AppError> {
        let asset = self
            .repo
            .asset_for_user(user_id)
            .await?
            .ok_or_else(|| AppError::NotFound("profile picture not found".into()))?;
        let bytes = self
            .storage
            .read(&asset.file_key, &asset.content_type, asset.legacy)?;
        Ok(ProfilePicture {
            content_type: asset.content_type,
            bytes,
        })
    }

    pub async fn delete_for_user(&self, user_id: &str) -> Result<(), AppError> {
        let current = self.repo.get_for_user(user_id).await?;
        self.repo.delete_for_user(user_id).await?;
        if let Some(current) = current {
            if let Some(asset) = current.uploaded_asset() {
                self.storage
                    .delete(&asset.file_key, &asset.content_type, asset.legacy);
            }
            if let Some(asset) = current.oauth_asset() {
                self.storage
                    .delete(&asset.file_key, &asset.content_type, asset.legacy);
            }
        }
        Ok(())
    }
}

pub(crate) trait ProfilePictureStorage: Send + Sync {
    fn write(&self, file_key: &str, content_type: &str, bytes: &[u8]) -> Result<(), AppError>;
    fn read(&self, file_key: &str, content_type: &str, legacy: bool) -> Result<Vec<u8>, AppError>;
    fn delete(&self, file_key: &str, content_type: &str, legacy: bool);
}

impl ProfilePictureStorage for FsProfilePictureStorage {
    fn write(&self, file_key: &str, content_type: &str, bytes: &[u8]) -> Result<(), AppError> {
        FsProfilePictureStorage::write(self, file_key, content_type, bytes)
    }

    fn read(&self, file_key: &str, content_type: &str, legacy: bool) -> Result<Vec<u8>, AppError> {
        FsProfilePictureStorage::read(self, file_key, content_type, legacy)
    }

    fn delete(&self, file_key: &str, content_type: &str, legacy: bool) {
        FsProfilePictureStorage::delete(self, file_key, content_type, legacy)
    }
}

#[derive(Clone)]
pub struct ProfilePictureServiceHandle {
    service: ProfilePictureService<SurrealProfilePictureRepo, FsProfilePictureStorage>,
}

impl ProfilePictureServiceHandle {
    pub fn build(db: Arc<Database>, file_dir: String, legacy_dir: String) -> Self {
        Self {
            service: ProfilePictureService::new(
                SurrealProfilePictureRepo::new(db),
                FsProfilePictureStorage::new(file_dir, legacy_dir),
            ),
        }
    }

    pub async fn has_oauth_picture_for_url(
        &self,
        user_id: &str,
        picture_url: &str,
    ) -> Result<bool, AppError> {
        self.service
            .has_oauth_picture_for_url(user_id, picture_url)
            .await
    }

    pub async fn store_uploaded(
        &self,
        user_id: &str,
        file_type: ProfilePictureFileType,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        self.service
            .store_uploaded(user_id, file_type, width, height, bytes)
            .await
    }

    pub async fn clear_uploaded(&self, user_id: &str) -> Result<(), AppError> {
        self.service.clear_uploaded(user_id).await
    }

    pub async fn store_oauth(
        &self,
        user_id: &str,
        picture_url: &str,
        file_type: ProfilePictureFileType,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        self.service
            .store_oauth(user_id, picture_url, file_type, width, height, bytes)
            .await
    }

    pub async fn get_for_user(&self, user_id: &str) -> Result<ProfilePicture, AppError> {
        self.service.get_for_user(user_id).await
    }

    pub async fn delete_for_user(&self, user_id: &str) -> Result<(), AppError> {
        self.service.delete_for_user(user_id).await
    }
}
