use serde::{Deserialize, Serialize};
use surrealdb::types::{RecordId, SurrealValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfilePictureFileType {
    Jpeg,
    Png,
}

impl ProfilePictureFileType {
    pub fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => ".jpeg",
            Self::Png => ".png",
        }
    }

    pub fn from_mime(value: &str) -> Option<Self> {
        match value {
            "image/jpeg" => Some(Self::Jpeg),
            "image/png" => Some(Self::Png),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, SurrealValue)]
pub(crate) struct ProfilePictureRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<RecordId>,
    pub owner: RecordId,
    pub uploaded_file_key: Option<String>,
    pub uploaded_content_type: Option<String>,
    pub uploaded_width: Option<u32>,
    pub uploaded_height: Option<u32>,
    #[serde(default)]
    pub uploaded_is_legacy: bool,
    pub oauth_file_key: Option<String>,
    pub oauth_content_type: Option<String>,
    pub oauth_width: Option<u32>,
    pub oauth_height: Option<u32>,
    #[serde(default)]
    pub oauth_is_legacy: bool,
    pub oauth_picture_url: Option<String>,
}

impl ProfilePictureRecord {
    pub fn preferred_asset(&self) -> Option<ProfilePictureAsset> {
        if let (Some(file_key), Some(content_type)) = (
            self.uploaded_file_key.clone(),
            self.uploaded_content_type.clone(),
        ) {
            return Some(ProfilePictureAsset {
                file_key,
                content_type,
                legacy: self.uploaded_is_legacy,
            });
        }
        match (self.oauth_file_key.clone(), self.oauth_content_type.clone()) {
            (Some(file_key), Some(content_type)) => Some(ProfilePictureAsset {
                file_key,
                content_type,
                legacy: self.oauth_is_legacy,
            }),
            _ => None,
        }
    }

    pub fn oauth_asset(&self) -> Option<ProfilePictureAsset> {
        Some(ProfilePictureAsset {
            file_key: self.oauth_file_key.clone()?,
            content_type: self.oauth_content_type.clone()?,
            legacy: self.oauth_is_legacy,
        })
    }

    pub fn uploaded_asset(&self) -> Option<ProfilePictureAsset> {
        Some(ProfilePictureAsset {
            file_key: self.uploaded_file_key.clone()?,
            content_type: self.uploaded_content_type.clone()?,
            legacy: self.uploaded_is_legacy,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProfilePictureAsset {
    pub file_key: String,
    pub content_type: String,
    pub legacy: bool,
}

#[derive(Clone, Debug)]
pub struct ProfilePicture {
    pub content_type: String,
    pub bytes: Vec<u8>,
}
