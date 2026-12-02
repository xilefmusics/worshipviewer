use std::sync::Arc;

use async_trait::async_trait;
use surrealdb::types::RecordId;

use crate::database::{Database, surreal_take_errors};
use crate::error::AppError;
use crate::resources::user::user_resource;

use super::model::{ProfilePictureAsset, ProfilePictureRecord};
use super::repository::ProfilePictureRepository;

#[derive(Clone)]
pub(crate) struct SurrealProfilePictureRepo {
    db: Arc<Database>,
}

impl SurrealProfilePictureRepo {
    pub fn new(db: Arc<Database>) -> Self {
        Self { db }
    }

    fn owner_and_picture_id(user_id: &str) -> Result<(RecordId, RecordId), AppError> {
        let (_, key) = user_resource(user_id)?;
        Ok((
            RecordId::new("user", key.clone()),
            RecordId::new("profile_picture", key),
        ))
    }
}

#[async_trait]
impl ProfilePictureRepository for SurrealProfilePictureRepo {
    async fn get_for_user(&self, user_id: &str) -> Result<Option<ProfilePictureRecord>, AppError> {
        let (_, picture_id) = Self::owner_and_picture_id(user_id)?;
        Ok(self.db.db.select(picture_id).await?)
    }

    async fn set_uploaded(
        &self,
        user_id: &str,
        file_key: &str,
        content_type: &str,
        width: u32,
        height: u32,
    ) -> Result<(), AppError> {
        let (owner, picture_id) = Self::owner_and_picture_id(user_id)?;
        let mut response = self
            .db
            .db
            .query(
                "BEGIN TRANSACTION; \
                 UPSERT $picture SET owner = $owner, uploaded_file_key = $file_key, \
                   uploaded_content_type = $content_type, uploaded_width = $width, \
                   uploaded_height = $height, uploaded_is_legacy = false; \
                 UPDATE $owner SET has_uploaded_profile_picture = true, has_profile_picture = true; \
                 COMMIT TRANSACTION;",
            )
            .bind(("picture", picture_id))
            .bind(("owner", owner))
            .bind(("file_key", file_key.to_owned()))
            .bind(("content_type", content_type.to_owned()))
            .bind(("width", width))
            .bind(("height", height))
            .await?;
        surreal_take_errors("profile_picture.set_uploaded", &mut response)?;
        response.check().map_err(|e| {
            crate::log_and_convert!(AppError::database, "profile_picture.set_uploaded.check", e)
        })?;
        Ok(())
    }

    async fn clear_uploaded(&self, user_id: &str, has_oauth_picture: bool) -> Result<(), AppError> {
        let (owner, picture_id) = Self::owner_and_picture_id(user_id)?;
        let mut response = self
            .db
            .db
            .query(
                "BEGIN TRANSACTION; \
                 UPDATE $picture SET uploaded_file_key = NONE, uploaded_content_type = NONE, \
                   uploaded_width = NONE, uploaded_height = NONE, uploaded_is_legacy = false; \
                 UPDATE $owner SET has_uploaded_profile_picture = false, \
                   has_profile_picture = $has_oauth_picture; \
                 COMMIT TRANSACTION;",
            )
            .bind(("picture", picture_id))
            .bind(("owner", owner))
            .bind(("has_oauth_picture", has_oauth_picture))
            .await?;
        surreal_take_errors("profile_picture.clear_uploaded", &mut response)?;
        response.check().map_err(|e| {
            crate::log_and_convert!(
                AppError::database,
                "profile_picture.clear_uploaded.check",
                e
            )
        })?;
        Ok(())
    }

    async fn set_oauth(
        &self,
        user_id: &str,
        picture_url: &str,
        file_key: &str,
        content_type: &str,
        width: u32,
        height: u32,
    ) -> Result<(), AppError> {
        let (owner, picture_id) = Self::owner_and_picture_id(user_id)?;
        let mut response = self
            .db
            .db
            .query(
                "BEGIN TRANSACTION; \
                 UPSERT $picture SET owner = $owner, oauth_file_key = $file_key, \
                   oauth_content_type = $content_type, oauth_width = $width, oauth_height = $height, \
                   oauth_is_legacy = false, oauth_picture_url = $picture_url; \
                 UPDATE $owner SET has_profile_picture = true; \
                 COMMIT TRANSACTION;",
            )
            .bind(("picture", picture_id))
            .bind(("owner", owner))
            .bind(("file_key", file_key.to_owned()))
            .bind(("content_type", content_type.to_owned()))
            .bind(("width", width))
            .bind(("height", height))
            .bind(("picture_url", picture_url.to_owned()))
            .await?;
        surreal_take_errors("profile_picture.set_oauth", &mut response)?;
        response.check().map_err(|e| {
            crate::log_and_convert!(AppError::database, "profile_picture.set_oauth.check", e)
        })?;
        Ok(())
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), AppError> {
        let (owner, picture_id) = Self::owner_and_picture_id(user_id)?;
        let mut response = self
            .db
            .db
            .query(
                "BEGIN TRANSACTION; \
                 DELETE $picture; \
                 UPDATE $owner SET has_profile_picture = false, has_uploaded_profile_picture = false; \
                 COMMIT TRANSACTION;",
            )
            .bind(("picture", picture_id))
            .bind(("owner", owner))
            .await?;
        surreal_take_errors("profile_picture.delete_for_user", &mut response)?;
        response.check().map_err(|e| {
            crate::log_and_convert!(
                AppError::database,
                "profile_picture.delete_for_user.check",
                e
            )
        })?;
        Ok(())
    }

    async fn has_oauth_picture_for_url(
        &self,
        user_id: &str,
        picture_url: &str,
    ) -> Result<bool, AppError> {
        let Some(record) = self.get_for_user(user_id).await? else {
            return Ok(false);
        };
        Ok(record.oauth_file_key.is_some()
            && record.oauth_picture_url.as_deref() == Some(picture_url))
    }

    async fn asset_for_user(&self, user_id: &str) -> Result<Option<ProfilePictureAsset>, AppError> {
        Ok(self
            .get_for_user(user_id)
            .await?
            .and_then(|picture| picture.preferred_asset()))
    }
}
