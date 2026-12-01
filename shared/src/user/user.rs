use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[cfg(feature = "backend")]
#[allow(unused_imports)]
use serde_json::json;

use super::Role;

#[cfg_attr(feature = "backend", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[cfg_attr(
    feature = "backend",
    schema(example = json!({
        "id": "usr_example",
        "email": "singer@example.com",
        "role": "default",
        "created_at": "2026-01-01T12:00:00Z",
        "has_profile_picture": false,
        "has_uploaded_profile_picture": false
    }))
)]
pub struct User {
    pub id: String,
    pub email: String,
    pub role: Role,
    pub created_at: DateTime<Utc>,
    /// Whether a user-uploaded or cached OAuth profile picture is available.
    #[serde(default)]
    pub has_profile_picture: bool,
    /// Whether the available picture was uploaded by the user.
    #[serde(default)]
    pub has_uploaded_profile_picture: bool,
}

impl User {
    #[cfg(feature = "backend")]
    pub fn new<S: Into<String>>(email: S) -> Self {
        Self {
            id: String::new(),
            email: email.into().to_lowercase(),
            role: Role::default(),
            created_at: Utc::now(),
            has_profile_picture: false,
            has_uploaded_profile_picture: false,
        }
    }
}
