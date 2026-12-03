use std::str::FromStr;

use chrono::{DateTime, Utc};
use openidconnect::Nonce;
use openidconnect::PkceCodeVerifier;
use serde::{Deserialize, Serialize};
use shared::user::{SessionClientInfo, SessionDeviceType};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::database::Database;
use crate::error::AppError;

use super::OidcProvider;

#[derive(Debug)]
pub struct PendingOidc {
    pub pkce_verifier: PkceCodeVerifier,
    pub nonce: Nonce,
    pub redirect_to: Option<String>,
    pub native_login: Option<PendingNativeLogin>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub provider: OidcProvider,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNativeLogin {
    pub state: String,
    pub code_challenge: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeLoginHandoff {
    pub session_id: String,
    pub state: String,
    pub code_challenge: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PendingLoginConfirmation {
    pub user_id: String,
    pub provider: String,
    pub redirect_to: String,
    pub client_info: Option<SessionClientInfo>,
    pub expires_at: DateTime<Utc>,
}

pub trait Model {
    async fn remember_oidc_state(&self, key: &str, value: PendingOidc) -> Result<(), AppError>;
    async fn take_oidc_state(&self, key: &str) -> Result<Option<PendingOidc>, AppError>;
    async fn cleanup_expired_oidc_states(&self) -> Result<(), AppError>;
    async fn remember_native_handoff(
        &self,
        code: &str,
        value: NativeLoginHandoff,
    ) -> Result<(), AppError>;
    async fn take_native_handoff(
        &self,
        code: &str,
        state: &str,
        code_challenge: &str,
    ) -> Result<Option<NativeLoginHandoff>, AppError>;
    async fn remember_login_confirmation(
        &self,
        token: &str,
        value: PendingLoginConfirmation,
    ) -> Result<(), AppError>;
    async fn take_login_confirmation(
        &self,
        token: &str,
    ) -> Result<Option<PendingLoginConfirmation>, AppError>;
}

impl Model for Database {
    async fn remember_oidc_state(&self, key: &str, value: PendingOidc) -> Result<(), AppError> {
        let record = OidcStateRecord::new(value);

        let _: Option<OidcStateRecord> = self
            .db
            .create(("oidc_state", key))
            .content(record)
            .await
            .map_err(|e| crate::log_and_convert!(AppError::database, "oidc_state.create", e))?;

        Ok(())
    }

    async fn take_oidc_state(&self, key: &str) -> Result<Option<PendingOidc>, AppError> {
        let record: Option<OidcStateRecord> = self
            .db
            .select(("oidc_state", key))
            .await
            .map_err(|e| crate::log_and_convert!(AppError::database, "oidc_state.select", e))?;

        let Some(record) = record else {
            return Ok(None);
        };

        let _: Option<OidcStateRecord> = self
            .db
            .delete(("oidc_state", key))
            .await
            .map_err(|e| crate::log_and_convert!(AppError::database, "oidc_state.delete", e))?;

        let pending = record.into_pending();
        if pending.expires_at <= Utc::now() {
            return Ok(None);
        }

        Ok(Some(pending))
    }

    async fn cleanup_expired_oidc_states(&self) -> Result<(), AppError> {
        self.db
            .query("DELETE oidc_state WHERE expires_at <= time::now()")
            .await
            .map_err(|e| crate::log_and_convert!(AppError::database, "oidc_state.cleanup", e))?;
        Ok(())
    }

    async fn remember_native_handoff(
        &self,
        code: &str,
        value: NativeLoginHandoff,
    ) -> Result<(), AppError> {
        let record = NativeLoginHandoffRecord::new(value);
        let code_hash = hash_handoff_code(code);
        self.db
            .query(
                "DELETE native_oidc_handoff WHERE expires_at <= time::now();\
                 CREATE type::record('native_oidc_handoff', $code_hash) CONTENT $record;",
            )
            .bind(("code_hash", code_hash))
            .bind(("record", record))
            .await
            .map_err(|e| crate::log_and_convert!(AppError::database, "native_handoff.create", e))?;
        Ok(())
    }

    async fn take_native_handoff(
        &self,
        code: &str,
        state: &str,
        code_challenge: &str,
    ) -> Result<Option<NativeLoginHandoff>, AppError> {
        let code_hash = hash_handoff_code(code);
        let mut response = self
            .db
            .query(
                "DELETE type::record('native_oidc_handoff', $code_hash) \
                 WHERE state = $state AND code_challenge = $code_challenge \
                   AND expires_at > time::now() RETURN BEFORE;",
            )
            .bind(("code_hash", code_hash))
            .bind(("state", state.to_owned()))
            .bind(("code_challenge", code_challenge.to_owned()))
            .await
            .map_err(|e| crate::log_and_convert!(AppError::database, "native_handoff.take", e))?;
        let rows: Vec<NativeLoginHandoffRecord> = response
            .take(0)
            .map_err(|e| crate::log_and_convert!(AppError::database, "native_handoff.take", e))?;
        Ok(rows
            .into_iter()
            .next()
            .map(NativeLoginHandoffRecord::into_handoff))
    }

    async fn remember_login_confirmation(
        &self,
        token: &str,
        value: PendingLoginConfirmation,
    ) -> Result<(), AppError> {
        let record = LoginConfirmationRecord::new(value);
        let mut response = self
            .db
            .query(
                "DELETE oidc_login_confirmation WHERE expires_at <= time::now();\
                 CREATE type::record('oidc_login_confirmation', $token_hash) CONTENT $record;",
            )
            .bind(("token_hash", hash_login_confirmation_token(token)))
            .bind(("record", record))
            .await
            .map_err(|e| {
                crate::log_and_convert!(AppError::database, "oidc_login_confirmation.create", e)
            })?;
        crate::database::surreal_take_errors("oidc_login_confirmation.create", &mut response)?;
        Ok(())
    }

    async fn take_login_confirmation(
        &self,
        token: &str,
    ) -> Result<Option<PendingLoginConfirmation>, AppError> {
        let token_hash = hash_login_confirmation_token(token);
        let mut response = self
            .db
            .query(
                "DELETE oidc_login_confirmation WHERE expires_at <= time::now();\
                 DELETE type::record('oidc_login_confirmation', $token_hash) \
                 WHERE expires_at > time::now() RETURN BEFORE;",
            )
            .bind(("token_hash", token_hash))
            .await
            .map_err(|e| {
                crate::log_and_convert!(AppError::database, "oidc_login_confirmation.take", e)
            })?;
        crate::database::surreal_take_errors("oidc_login_confirmation.take", &mut response)?;
        let rows: Vec<LoginConfirmationRecord> = response.take(1).map_err(|e| {
            crate::log_and_convert!(AppError::database, "oidc_login_confirmation.take_decode", e)
        })?;
        Ok(rows
            .into_iter()
            .next()
            .map(LoginConfirmationRecord::into_confirmation))
    }
}

/// Persisted shape for table `oidc_state` (SCHEMAFULL). Every serialized field here must have a
/// matching `DEFINE FIELD` for `oidc_state` under `backend/db-migrations`; new columns require an
/// additive `.surql` migration so existing databases stay migratable.
#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct OidcStateRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<RecordId>,
    pkce_verifier: String,
    nonce: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    redirect_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_code_challenge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    created_at: Datetime,
    expires_at: Datetime,
}

impl OidcStateRecord {
    fn new(pending: PendingOidc) -> Self {
        let PendingOidc {
            pkce_verifier,
            nonce,
            redirect_to,
            native_login,
            created_at,
            expires_at,
            provider,
        } = pending;

        Self {
            id: None,
            pkce_verifier: pkce_verifier.secret().clone(),
            nonce: nonce.secret().to_owned(),
            redirect_to,
            native_state: native_login.as_ref().map(|native| native.state.clone()),
            native_code_challenge: native_login
                .as_ref()
                .map(|native| native.code_challenge.clone()),
            provider: Some(provider.to_string()),
            created_at: created_at.into(),
            expires_at: expires_at.into(),
        }
    }

    fn into_pending(self) -> PendingOidc {
        PendingOidc {
            pkce_verifier: PkceCodeVerifier::new(self.pkce_verifier),
            nonce: Nonce::new(self.nonce),
            redirect_to: self.redirect_to,
            native_login: self.native_state.zip(self.native_code_challenge).map(
                |(state, code_challenge)| PendingNativeLogin {
                    state,
                    code_challenge,
                },
            ),
            created_at: DateTime::<Utc>::from(self.created_at),
            expires_at: DateTime::<Utc>::from(self.expires_at),
            provider: self
                .provider
                .as_deref()
                .and_then(|value| OidcProvider::from_str(value).ok())
                .unwrap_or(OidcProvider::Google),
        }
    }
}

/// Persisted one-time desktop callback codes. The raw code never reaches the database: its
/// SHA-256 digest is used as the record id so database reads cannot be used to mint app sessions.
#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct NativeLoginHandoffRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<RecordId>,
    session_id: String,
    state: String,
    code_challenge: String,
    created_at: Datetime,
    expires_at: Datetime,
}

impl NativeLoginHandoffRecord {
    fn new(handoff: NativeLoginHandoff) -> Self {
        Self {
            id: None,
            session_id: handoff.session_id,
            state: handoff.state,
            code_challenge: handoff.code_challenge,
            created_at: handoff.created_at.into(),
            expires_at: handoff.expires_at.into(),
        }
    }

    fn into_handoff(self) -> NativeLoginHandoff {
        NativeLoginHandoff {
            session_id: self.session_id,
            state: self.state,
            code_challenge: self.code_challenge,
            created_at: DateTime::<Utc>::from(self.created_at),
            expires_at: DateTime::<Utc>::from(self.expires_at),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct LoginConfirmationRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<RecordId>,
    user_id: String,
    provider: String,
    redirect_to: String,
    browser: Option<String>,
    operating_system: Option<String>,
    device_type: Option<String>,
    expires_at: Datetime,
}

impl LoginConfirmationRecord {
    fn new(confirmation: PendingLoginConfirmation) -> Self {
        let client_info = confirmation.client_info;
        Self {
            id: None,
            user_id: confirmation.user_id,
            provider: confirmation.provider,
            redirect_to: confirmation.redirect_to,
            browser: client_info.as_ref().and_then(|info| info.browser.clone()),
            operating_system: client_info
                .as_ref()
                .and_then(|info| info.operating_system.clone()),
            device_type: client_info.and_then(|info| {
                info.device_type.map(|device_type| match device_type {
                    SessionDeviceType::Desktop => "desktop".to_owned(),
                    SessionDeviceType::Mobile => "mobile".to_owned(),
                    SessionDeviceType::Tablet => "tablet".to_owned(),
                })
            }),
            expires_at: confirmation.expires_at.into(),
        }
    }

    fn into_confirmation(self) -> PendingLoginConfirmation {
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
        PendingLoginConfirmation {
            user_id: self.user_id,
            provider: self.provider,
            redirect_to: self.redirect_to,
            client_info,
            expires_at: DateTime::<Utc>::from(self.expires_at),
        }
    }
}

fn hash_handoff_code(code: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, code.as_bytes());
    hex::encode(digest.as_ref())
}

fn hash_login_confirmation_token(token: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, token.as_bytes());
    hex::encode(digest.as_ref())
}
