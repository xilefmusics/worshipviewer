#[cfg(feature = "backend")]
use chrono::Duration;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[cfg(feature = "backend")]
#[allow(unused_imports)]
use serde_json::json;

use crate::team::TeamUser;

use super::User;

/// Wire representation of a session. `user` is a [`TeamUser`] link unless the client
/// passes `expand=user`, in which case it is the full [`User`] object. `client_info` contains
/// best-effort parsed sign-in browser and device details; raw User-Agent values are not stored.
#[cfg_attr(feature = "backend", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "backend",
    schema(example = json!({
        "id": "550e8400-e29b-41d4-a716-446655440000",
        "user": { "id": "user-1", "email": "singer@example.com" },
        "created_at": "2024-01-01T12:00:00Z",
        "expires_at": "2025-01-01T12:00:00Z",
        "client_info": {
            "browser": "Firefox",
            "operating_system": "Linux",
            "device_type": "desktop"
        }
    }))
)]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionBody {
    pub id: String,
    pub user: SessionUserBody,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub client_info: Option<SessionClientInfo>,
}

/// Best-effort, parsed client details captured when a session is created by sign-in.
#[cfg_attr(feature = "backend", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionClientInfo {
    pub browser: Option<String>,
    pub operating_system: Option<String>,
    pub device_type: Option<SessionDeviceType>,
}

#[cfg_attr(feature = "backend", derive(utoipa::ToSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionDeviceType {
    Desktop,
    Mobile,
    Tablet,
}

#[cfg_attr(feature = "backend", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SessionUserBody {
    /// Try full user first so link-shaped JSON (missing required user fields) falls through to [`TeamUser`].
    Expanded(User),
    Link(TeamUser),
}

impl SessionBody {
    pub fn from_session(session: Session, expand_user: bool) -> Self {
        let user = if expand_user {
            SessionUserBody::Expanded(session.user)
        } else {
            SessionUserBody::Link(TeamUser {
                id: session.user.id.clone(),
                email: session.user.email.clone(),
            })
        };
        Self {
            id: session.id,
            user,
            created_at: session.created_at,
            expires_at: session.expires_at,
            client_info: session.client_info,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub struct Session {
    pub id: String,
    pub user: User,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub client_info: Option<SessionClientInfo>,
}

impl Session {
    #[cfg(feature = "backend")]
    pub fn new(user: User, ttl_seconds: i64) -> Self {
        let now = Utc::now();
        let expires_at = if ttl_seconds > 0 {
            now + Duration::seconds(ttl_seconds)
        } else {
            now
        };

        Self {
            id: uuid::Uuid::new_v4().to_string(),
            user,
            created_at: now,
            expires_at,
            client_info: None,
        }
    }

    #[cfg(feature = "backend")]
    pub fn with_client_info(mut self, client_info: Option<SessionClientInfo>) -> Self {
        self.client_info = client_info;
        self
    }

    #[cfg(feature = "backend")]
    pub fn admin(user: User, ttl_seconds: i64) -> Self {
        let mut session = Self::new(user, ttl_seconds);
        session.id = "admin".into();
        session
    }
}
