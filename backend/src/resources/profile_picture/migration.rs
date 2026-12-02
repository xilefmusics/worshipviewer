use super::model::{ProfilePictureAsset, ProfilePictureRecord};
use super::storage::FsProfilePictureStorage;
use crate::database::{Database, surreal_take_errors};
use crate::error::AppError;

/// Retain legacy files because other records may still refer to them.
pub async fn migrate_legacy_pictures(
    db: &Database,
    profile_dir: String,
    legacy_dir: String,
) -> Result<(), AppError> {
    let mut response = db.db.query("SELECT * FROM profile_picture WHERE uploaded_is_legacy = true OR oauth_is_legacy = true").await?;
    surreal_take_errors("profile_picture.migration.select", &mut response)?;
    let records: Vec<ProfilePictureRecord> = response.take(0)?;
    let storage = FsProfilePictureStorage::new(profile_dir, legacy_dir);
    for record in records {
        let Some(ref id) = record.id else { continue };
        for (uploaded, asset) in [
            (true, record.uploaded_asset()),
            (false, record.oauth_asset()),
        ] {
            let Some(asset) = asset.filter(|asset| asset.legacy) else {
                continue;
            };
            if let Err(error) = migrate_asset(db, &storage, id, uploaded, &asset).await {
                tracing::warn!(picture = ?id, error = %error, "legacy profile picture migration failed; will retry on startup");
            }
        }
    }
    Ok(())
}

async fn migrate_asset(
    db: &Database,
    storage: &FsProfilePictureStorage,
    id: &surrealdb::types::RecordId,
    uploaded: bool,
    asset: &ProfilePictureAsset,
) -> Result<(), AppError> {
    let bytes = storage.read(&asset.file_key, &asset.content_type, true)?;
    let new_key = format!("profile-{}", uuid::Uuid::new_v4());
    storage.write(&new_key, &asset.content_type, &bytes)?;
    let query = if uploaded {
        "UPDATE $id SET uploaded_file_key = $new_key, uploaded_is_legacy = false WHERE uploaded_is_legacy = true AND uploaded_file_key = $old_key AND uploaded_content_type = $content_type"
    } else {
        "UPDATE $id SET oauth_file_key = $new_key, oauth_is_legacy = false WHERE oauth_is_legacy = true AND oauth_file_key = $old_key AND oauth_content_type = $content_type"
    };
    let result = async {
        let mut response = db
            .db
            .query(query)
            .bind(("id", id.clone()))
            .bind(("new_key", new_key.clone()))
            .bind(("old_key", asset.file_key.clone()))
            .bind(("content_type", asset.content_type.clone()))
            .await?;
        surreal_take_errors("profile_picture.migration.update", &mut response)?;
        let updated: Vec<ProfilePictureRecord> = response.take(0)?;
        Ok::<bool, AppError>(!updated.is_empty())
    }
    .await;
    if matches!(result, Ok(false)) {
        storage.delete(&new_key, &asset.content_type, false);
    }
    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::profile_picture::ProfilePictureServiceHandle;
    use crate::test_helpers::{create_user, test_db};
    use surrealdb::types::RecordId;

    #[tokio::test]
    async fn copies_both_pictures_and_retries_missing_files() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "migration@test.local").await.unwrap();
        let (_, key) = crate::resources::user::user_resource(&user.id).unwrap();
        let id = RecordId::new("profile_picture", key.clone());
        let owner = RecordId::new("user", key);
        db.db.query("CREATE $id SET owner = $owner, uploaded_file_key = 'upload', uploaded_content_type = 'image/png', uploaded_is_legacy = true, oauth_file_key = 'oauth', oauth_content_type = 'image/jpeg', oauth_is_legacy = true")
            .bind(("id", id.clone())).bind(("owner", owner)).await.unwrap().check().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("blobs");
        let profile = dir.path().join("pictures");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("upload.png"), b"upload bytes").unwrap();
        let profile_dir = profile.to_string_lossy().into_owned();
        let legacy_dir = legacy.to_string_lossy().into_owned();
        migrate_legacy_pictures(&db, profile_dir.clone(), legacy_dir.clone())
            .await
            .unwrap();
        let first: ProfilePictureRecord = db.db.select(id.clone()).await.unwrap().unwrap();
        assert!(!first.uploaded_is_legacy);
        assert!(first.oauth_is_legacy);
        assert_eq!(
            std::fs::read(profile.join(format!("{}.png", first.uploaded_file_key.unwrap())))
                .unwrap(),
            b"upload bytes"
        );
        std::fs::write(legacy.join("oauth.jpeg"), b"oauth bytes").unwrap();
        migrate_legacy_pictures(&db, profile_dir.clone(), legacy_dir.clone())
            .await
            .unwrap();
        let second: ProfilePictureRecord = db.db.select(id.clone()).await.unwrap().unwrap();
        assert!(!second.oauth_is_legacy);
        assert_eq!(
            std::fs::read(profile.join(format!("{}.jpeg", second.oauth_file_key.clone().unwrap())))
                .unwrap(),
            b"oauth bytes"
        );
        migrate_legacy_pictures(&db, profile_dir.clone(), legacy_dir.clone())
            .await
            .unwrap();
        let third: ProfilePictureRecord = db.db.select(id).await.unwrap().unwrap();
        assert_eq!(second.uploaded_file_key, third.uploaded_file_key);
        assert_eq!(second.oauth_file_key, third.oauth_file_key);
        assert!(legacy.join("upload.png").exists());
        let service = ProfilePictureServiceHandle::build(db, profile_dir, legacy_dir);
        assert_eq!(
            service.get_for_user(&user.id).await.unwrap().bytes,
            b"upload bytes"
        );
    }
}
