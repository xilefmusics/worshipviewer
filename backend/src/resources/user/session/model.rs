use serde::{Deserialize, Serialize};
use shared::user::{SessionClientInfo, SessionDeviceType};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use super::Session;
use crate::database::record_id_string;
use crate::resources::user::UserRecord;

#[derive(Clone, Debug, Deserialize, Serialize, SurrealValue)]
pub struct SessionRecord {
    pub id: RecordId,
    pub user: UserRecord,
    pub created_at: Datetime,
    pub expires_at: Datetime,
    #[serde(default)]
    pub browser: Option<String>,
    #[serde(default)]
    pub operating_system: Option<String>,
    #[serde(default)]
    pub device_type: Option<String>,
}

impl SessionRecord {
    pub fn into_session(self) -> Session {
        let client_info = (self.browser.is_some()
            || self.operating_system.is_some()
            || self.device_type.is_some())
        .then(|| SessionClientInfo {
            browser: self.browser,
            operating_system: self.operating_system,
            device_type: self.device_type.and_then(|value| match value.as_str() {
                "desktop" => Some(SessionDeviceType::Desktop),
                "mobile" => Some(SessionDeviceType::Mobile),
                "tablet" => Some(SessionDeviceType::Tablet),
                _ => None,
            }),
        });

        Session {
            id: record_id_string(&self.id),
            user: self.user.into_user(),
            created_at: self.created_at.into(),
            expires_at: self.expires_at.into(),
            client_info,
        }
    }
}

#[derive(Debug, Serialize, SurrealValue)]
pub struct SessionCreateRecord {
    pub user: RecordId,
    pub expires_at: Datetime,
    pub browser: Option<String>,
    pub operating_system: Option<String>,
    pub device_type: Option<String>,
}

impl SessionCreateRecord {
    pub fn from_session(session: Session) -> Self {
        Self {
            user: RecordId::new("user", session.user.id),
            expires_at: session.expires_at.into(),
            browser: session
                .client_info
                .as_ref()
                .and_then(|info| info.browser.clone()),
            operating_system: session
                .client_info
                .as_ref()
                .and_then(|info| info.operating_system.clone()),
            device_type: session.client_info.and_then(|info| {
                info.device_type.map(|device_type| match device_type {
                    SessionDeviceType::Desktop => "desktop".to_owned(),
                    SessionDeviceType::Mobile => "mobile".to_owned(),
                    SessionDeviceType::Tablet => "tablet".to_owned(),
                })
            }),
        }
    }
}

#[derive(Deserialize, Debug, SurrealValue)]
pub struct SessionIdRecord {
    pub id: RecordId,
}
