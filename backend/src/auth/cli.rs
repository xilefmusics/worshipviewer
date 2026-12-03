use actix_web::{
    HttpRequest, HttpResponse, get,
    http::header,
    post,
    web::{Data, Json, Path, Query},
};
use chrono::{DateTime, Duration, Utc};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use shared::user::{Session, SessionClientInfo, SessionDeviceType};
use surrealdb::types::{Datetime, RecordId, SurrealValue};
use url::Url;
use utoipa::{IntoParams, ToSchema};

use super::AuthorizationContext;
use crate::{
    auth::load_authorization_context, database::Database, error::AppError, mcp::McpOauthConfig,
    resources::user::service::UserServiceHandle,
    resources::user::session::service::SessionServiceHandle, settings::CookieConfig,
};

const AUTH_REQUEST_TTL_SECONDS: i64 = 10 * 60;
const AUTH_CODE_TTL_SECONDS: i64 = 2 * 60;
const CLI_SESSION_TTL_SECONDS: i64 = 12 * 60 * 60;
const CLI_CLIENT_NAME: &str = "Worship Viewer CLI";

#[utoipa::path(
    get,
    path = "/auth/cli/authorize",
    operation_id = "cli_authorize",
    params(CliAuthorizeQuery),
    responses(
        (status = 302, description = "Redirects to the browser consent page; login is requested first when needed"),
        (status = 400, description = "Invalid PKCE or loopback callback parameters", body = crate::docs::Problem, content_type = "application/problem+json"),
        (status = 429, description = "Rate limit exceeded; slow down and retry", body = crate::docs::Problem, content_type = "application/problem+json")
    ),
    tag = "Auth"
)]
#[get("/cli/authorize")]
pub(crate) async fn authorize(
    db: Data<Database>,
    config: Data<McpOauthConfig>,
    query: Query<CliAuthorizeQuery>,
) -> Result<HttpResponse, AppError> {
    if !valid_cli_state(&query.state)
        || !valid_code_challenge(&query.code_challenge)
        || !valid_loopback_redirect(&query.redirect_uri)
    {
        return Err(AppError::invalid_request(
            "invalid CLI authorization request",
        ));
    }

    cleanup_expired_requests(db.get_ref()).await?;
    let request_id = random_token()?;
    let expires_at = Utc::now() + Duration::seconds(AUTH_REQUEST_TTL_SECONDS);
    create_record(
        db.get_ref(),
        "cli_auth_request",
        &request_id,
        CliAuthorizationRequestRecord {
            id: None,
            redirect_uri: query.redirect_uri.clone(),
            state: query.state.clone(),
            code_challenge: query.code_challenge.clone(),
            expires_at: expires_at.into(),
        },
    )
    .await?;

    Ok(HttpResponse::Found()
        .append_header((
            header::LOCATION,
            format!("{}/cli/consent?request_id={request_id}", config.issuer()),
        ))
        .append_header((header::CACHE_CONTROL, "no-store"))
        .finish())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct CliAuthorizeQuery {
    /// Ephemeral loopback callback URI bound to the authorization code.
    redirect_uri: String,
    /// Random CLI-generated value returned unchanged through the loopback callback.
    state: String,
    /// Base64url S256 challenge for the CLI-generated PKCE verifier.
    code_challenge: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct CliConsentRequestResponse {
    client_name: &'static str,
}

#[utoipa::path(
    get,
    path = "/auth/cli/requests/{request_id}",
    params(("request_id" = String, Path, description = "Short-lived CLI authorization request")),
    responses(
        (status = 200, description = "CLI access awaiting approval"),
        (status = 401, description = "Worship Viewer browser session required", body = crate::docs::Problem, content_type = "application/problem+json"),
        (status = 404, description = "Authorization request expired or not found", body = crate::docs::Problem, content_type = "application/problem+json")
    ),
    security(("SessionCookie" = [])),
    tag = "Auth"
)]
#[get("/cli/requests/{request_id}")]
pub(crate) async fn get_authorization_request(
    req: HttpRequest,
    db: Data<Database>,
    cookie_cfg: Data<CookieConfig>,
    path: Path<String>,
) -> Result<HttpResponse, AppError> {
    let _ctx = browser_context(&req, db.get_ref(), &cookie_cfg).await?;
    let Some(record) = get_request(db.get_ref(), &path).await? else {
        return Err(AppError::NotFound(
            "CLI authorization request not found".into(),
        ));
    };
    if DateTime::<Utc>::from(record.expires_at) <= Utc::now() {
        return Err(AppError::NotFound(
            "CLI authorization request not found".into(),
        ));
    }

    Ok(HttpResponse::Ok()
        .append_header((header::CACHE_CONTROL, "no-store"))
        .json(CliConsentRequestResponse {
            client_name: CLI_CLIENT_NAME,
        }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct CliConsentDecision {
    allow: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct CliConsentResult {
    redirect_to: String,
}

#[utoipa::path(
    post,
    path = "/auth/cli/requests/{request_id}",
    params(("request_id" = String, Path, description = "Short-lived CLI authorization request")),
    request_body = CliConsentDecision,
    responses(
        (status = 200, description = "Redirect destination for the loopback callback"),
        (status = 401, description = "Worship Viewer browser session required", body = crate::docs::Problem, content_type = "application/problem+json"),
        (status = 403, description = "Cross-origin consent rejected", body = crate::docs::Problem, content_type = "application/problem+json"),
        (status = 404, description = "Authorization request expired or already used", body = crate::docs::Problem, content_type = "application/problem+json")
    ),
    security(("SessionCookie" = [])),
    tag = "Auth"
)]
#[post("/cli/requests/{request_id}")]
pub(crate) async fn decide_authorization(
    req: HttpRequest,
    db: Data<Database>,
    cookie_cfg: Data<CookieConfig>,
    config: Data<McpOauthConfig>,
    path: Path<String>,
    body: Json<CliConsentDecision>,
) -> Result<HttpResponse, AppError> {
    if !same_origin(&req, &config) {
        return Err(AppError::forbidden());
    }
    let ctx = browser_context(&req, db.get_ref(), &cookie_cfg).await?;
    let Some(request) = take_request(db.get_ref(), &path).await? else {
        return Err(AppError::NotFound(
            "CLI authorization request not found".into(),
        ));
    };
    if DateTime::<Utc>::from(request.expires_at) <= Utc::now() {
        return Err(AppError::NotFound(
            "CLI authorization request not found".into(),
        ));
    }

    let mut redirect = Url::parse(&request.redirect_uri)
        .map_err(|_| AppError::invalid_request("invalid CLI callback URI"))?;
    if !body.allow {
        redirect
            .query_pairs_mut()
            .append_pair("error", "access_denied")
            .append_pair("state", &request.state);
        crate::audit!(
            "audit.auth.login.failure",
            provider = tracing::field::display(&"cli"),
            reason = tracing::field::display(&"consent_denied")
            ; "CLI authorization denied"
        );
        return Ok(HttpResponse::Ok()
            .append_header((header::CACHE_CONTROL, "no-store"))
            .json(CliConsentResult {
                redirect_to: redirect.to_string(),
            }));
    }

    let code = random_token()?;
    let expires_at = Utc::now() + Duration::seconds(AUTH_CODE_TTL_SECONDS);
    create_record(
        db.get_ref(),
        "cli_auth_code",
        &hash(&code),
        CliAuthorizationCodeRecord {
            id: None,
            user_id: ctx.user.id,
            redirect_uri: request.redirect_uri,
            state: request.state.clone(),
            code_challenge: request.code_challenge,
            expires_at: expires_at.into(),
        },
    )
    .await?;

    redirect
        .query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", &request.state);
    Ok(HttpResponse::Ok()
        .append_header((header::CACHE_CONTROL, "no-store"))
        .json(CliConsentResult {
            redirect_to: redirect.to_string(),
        }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct CliExchangeRequest {
    /// Short-lived, single-use authorization code returned to the local callback.
    code: String,
    /// Original CLI-generated state value.
    state: String,
    /// Original CLI-generated PKCE verifier.
    code_verifier: String,
    /// Original loopback callback URI.
    redirect_uri: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct CliTokenResponse {
    /// Opaque server-side session identifier. Treat as a secret bearer credential.
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    expires_at: DateTime<Utc>,
}

#[utoipa::path(
    post,
    path = "/auth/cli/exchange",
    request_body = CliExchangeRequest,
    responses(
        (status = 200, description = "Exchanges a valid code for a 12-hour bearer session", body = CliTokenResponse),
        (status = 400, description = "Malformed code exchange request", body = crate::docs::Problem, content_type = "application/problem+json"),
        (status = 401, description = "Authorization code invalid, expired, mismatched, or already used", body = crate::docs::Problem, content_type = "application/problem+json"),
        (status = 429, description = "Rate limit exceeded; slow down and retry", body = crate::docs::Problem, content_type = "application/problem+json")
    ),
    tag = "Auth"
)]
#[post("/cli/exchange")]
pub(crate) async fn exchange(
    db: Data<Database>,
    user_svc: Data<UserServiceHandle>,
    session_svc: Data<SessionServiceHandle>,
    payload: Json<CliExchangeRequest>,
) -> Result<HttpResponse, AppError> {
    if payload.code.is_empty()
        || payload.code.len() > 128
        || !valid_cli_state(&payload.state)
        || !valid_pkce_verifier(&payload.code_verifier)
        || !valid_loopback_redirect(&payload.redirect_uri)
    {
        return Err(AppError::invalid_request(
            "invalid CLI authorization code exchange",
        ));
    }

    let challenge = pkce_challenge(&payload.code_verifier);
    let Some(code) = take_code(
        db.get_ref(),
        &payload.code,
        &payload.state,
        &payload.redirect_uri,
        &challenge,
    )
    .await?
    else {
        crate::audit!(
            "audit.auth.login.failure",
            provider = tracing::field::display(&"cli"),
            reason = tracing::field::display(&"invalid_code")
            ; "CLI authorization code exchange failed"
        );
        return Err(AppError::Unauthorized);
    };

    let session = session_svc
        .create_session(
            Session::new(
                user_svc.get_user(&code.user_id).await?,
                CLI_SESSION_TTL_SECONDS,
            )
            .with_client_info(Some(SessionClientInfo {
                browser: Some(CLI_CLIENT_NAME.into()),
                operating_system: None,
                device_type: Some(SessionDeviceType::Desktop),
            })),
        )
        .await?;

    crate::audit!(
        "audit.auth.login.success",
        provider = tracing::field::display(&"cli"),
        user_id = tracing::field::display(&session.user.id),
        session_id = tracing::field::display(&session.id)
        ; "CLI login succeeded"
    );

    Ok(HttpResponse::Ok()
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .insert_header((header::PRAGMA, "no-cache"))
        .json(CliTokenResponse {
            access_token: session.id,
            token_type: "Bearer",
            expires_in: CLI_SESSION_TTL_SECONDS,
            expires_at: session.expires_at,
        }))
}

async fn browser_context(
    req: &HttpRequest,
    db: &Database,
    cookie_cfg: &CookieConfig,
) -> Result<AuthorizationContext, AppError> {
    let Some(session_id) = req
        .cookie(&cookie_cfg.name)
        .map(|cookie| cookie.value().to_owned())
    else {
        return Err(AppError::unauthorized());
    };
    load_authorization_context(db, &session_id)
        .await?
        .filter(|ctx| !ctx.session.expired)
        .ok_or(AppError::Unauthorized)
}

async fn cleanup_expired_requests(db: &Database) -> Result<(), AppError> {
    let mut response = db
        .db
        .query(
            "DELETE cli_auth_request WHERE expires_at <= time::now();\
             DELETE cli_auth_code WHERE expires_at <= time::now();",
        )
        .await
        .map_err(|error| crate::log_and_convert!(AppError::database, "cli_auth.cleanup", error))?;
    crate::database::surreal_take_errors("cli_auth.cleanup", &mut response)?;
    response
        .check()
        .map_err(|error| crate::log_and_convert!(AppError::database, "cli_auth.cleanup", error))?;
    Ok(())
}

async fn create_record<T: SurrealValue>(
    db: &Database,
    table: &str,
    id: &str,
    record: T,
) -> Result<(), AppError> {
    db.db
        .create::<Option<surrealdb::types::Value>>((table, id.to_owned()))
        .content(record)
        .await
        .map_err(|error| crate::log_and_convert!(AppError::database, "cli_auth.create", error))?;
    Ok(())
}

async fn get_request(
    db: &Database,
    id: &str,
) -> Result<Option<CliAuthorizationRequestRecord>, AppError> {
    db.db
        .select(("cli_auth_request", id.to_owned()))
        .await
        .map_err(|error| {
            crate::log_and_convert!(AppError::database, "cli_auth.request.select", error)
        })
}

async fn take_request(
    db: &Database,
    id: &str,
) -> Result<Option<CliAuthorizationRequestRecord>, AppError> {
    let mut response = db
        .db
        .query(
            "DELETE type::record('cli_auth_request', $id) \
             WHERE expires_at > time::now() RETURN BEFORE;",
        )
        .bind(("id", id.to_owned()))
        .await
        .map_err(|error| {
            crate::log_and_convert!(AppError::database, "cli_auth.request.take", error)
        })?;
    response.take(0).map_err(|error| {
        crate::log_and_convert!(AppError::database, "cli_auth.request.take_decode", error)
    })
}

async fn take_code(
    db: &Database,
    code: &str,
    state: &str,
    redirect_uri: &str,
    code_challenge: &str,
) -> Result<Option<CliAuthorizationCodeRecord>, AppError> {
    let code_hash = hash(code);
    let mut response = db
        .db
        .query(
            "DELETE type::record('cli_auth_code', $code_hash) \
             WHERE state = $state AND redirect_uri = $redirect_uri \
               AND code_challenge = $code_challenge AND expires_at > time::now() \
             RETURN BEFORE;",
        )
        .bind(("code_hash", code_hash))
        .bind(("state", state.to_owned()))
        .bind(("redirect_uri", redirect_uri.to_owned()))
        .bind(("code_challenge", code_challenge.to_owned()))
        .await
        .map_err(|error| {
            crate::log_and_convert!(AppError::database, "cli_auth.code.take", error)
        })?;
    response.take(0).map_err(|error| {
        crate::log_and_convert!(AppError::database, "cli_auth.code.take_decode", error)
    })
}

fn valid_cli_state(value: &str) -> bool {
    (22..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn valid_code_challenge(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn valid_pkce_verifier(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte))
}

fn valid_loopback_redirect(value: &str) -> bool {
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"))
        && url.port().is_some()
        && url.path() == "/callback"
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

fn same_origin(req: &HttpRequest, config: &McpOauthConfig) -> bool {
    let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Url::parse(value).ok())
    else {
        return false;
    };
    let request_origin = Url::parse(&format!(
        "{}://{}",
        req.connection_info().scheme(),
        req.connection_info().host()
    ))
    .ok();
    let configured_origin = Url::parse(config.issuer()).ok();
    request_origin
        .iter()
        .chain(configured_origin.iter())
        .any(|expected| same_url_origin(&origin, expected))
}

fn same_url_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

fn pkce_challenge(verifier: &str) -> String {
    base64_url(digest(&SHA256, verifier.as_bytes()).as_ref())
}

fn random_token() -> Result<String, AppError> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| AppError::database("secure random token generation failed"))?;
    Ok(base64_url(&bytes))
}

fn hash(value: &str) -> String {
    hex::encode(digest(&SHA256, value.as_bytes()).as_ref())
}

fn base64_url(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let a = chunk[0] as usize;
        let b = chunk.get(1).copied().unwrap_or(0) as usize;
        let c = chunk.get(2).copied().unwrap_or(0) as usize;
        output.push(ALPHABET[a >> 2] as char);
        output.push(ALPHABET[((a & 0x03) << 4) | (b >> 4)] as char);
        if chunk.len() > 1 {
            output.push(ALPHABET[((b & 0x0f) << 2) | (c >> 6)] as char);
        }
        if chunk.len() > 2 {
            output.push(ALPHABET[c & 0x3f] as char);
        }
    }
    output
}

#[derive(Debug, Deserialize, Serialize, SurrealValue)]
struct CliAuthorizationRequestRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<RecordId>,
    redirect_uri: String,
    state: String,
    code_challenge: String,
    expires_at: Datetime,
}

#[derive(Debug, Deserialize, Serialize, SurrealValue)]
struct CliAuthorizationCodeRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<RecordId>,
    user_id: String,
    redirect_uri: String,
    state: String,
    code_challenge: String,
    expires_at: Datetime,
}
