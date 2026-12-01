use async_trait::async_trait;

use crate::error::AppError;

use super::model::{ProfilePictureAsset, ProfilePictureRecord};

#[async_trait]
pub(crate) trait ProfilePictureRepository: Send + Sync {
    async fn get_for_user(&self, user_id: &str) -> Result<Option<ProfilePictureRecord>, AppError>;

    async fn set_uploaded(
        &self,
        user_id: &str,
        file_key: &str,
        content_type: &str,
        width: u32,
        height: u32,
    ) -> Result<(), AppError>;

    async fn clear_uploaded(&self, user_id: &str, has_oauth_picture: bool) -> Result<(), AppError>;

    async fn set_oauth(
        &self,
        user_id: &str,
        picture_url: &str,
        file_key: &str,
        content_type: &str,
        width: u32,
        height: u32,
    ) -> Result<(), AppError>;

    async fn delete_for_user(&self, user_id: &str) -> Result<(), AppError>;

    async fn has_oauth_picture_for_url(
        &self,
        user_id: &str,
        picture_url: &str,
    ) -> Result<bool, AppError>;

    async fn asset_for_user(&self, user_id: &str) -> Result<Option<ProfilePictureAsset>, AppError>;
}
