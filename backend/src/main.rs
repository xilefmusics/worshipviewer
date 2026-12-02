use std::sync::Arc;

use actix_web::middleware::Compat;
use actix_web::{App, HttpServer, web::Data};
use anyhow::{Context, Result as AnyResult};
use chrono::Utc;
use lettre::transport::smtp::authentication::Credentials;
use tracing::info;
use tracing_actix_web::TracingLogger;

use backend::auth;
use backend::auth::oidc;
use backend::database;
use backend::demodata;
use backend::docs;
use backend::frontend;
use backend::mail::MailService;
use backend::mcp::{McpGateway, McpOauthConfig};
use backend::resources;
use backend::resources::Session;
use backend::resources::blob::service::BlobServiceHandle;
use backend::resources::collection::service::CollectionServiceHandle;
use backend::resources::media::service::MediaServiceHandle;
use backend::resources::media_asset::service::MediaAssetServiceHandle;
use backend::resources::profile_picture::ProfilePictureServiceHandle;
use backend::resources::room::MessageRoomService;
use backend::resources::setlist::{SetlistService, SurrealSetlistRepo};
use backend::resources::song::service::SongServiceHandle;
use backend::resources::team::TeamServiceHandle;
use backend::resources::team::invitation::InvitationServiceHandle;
use backend::resources::user::service::UserServiceHandle;
use backend::resources::user::session::service::SessionServiceHandle;
use backend::resources::user::{Role as UserRole, User};
use backend::settings::Settings;

#[actix_web::main]
async fn main() -> AnyResult<()> {
    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|e| anyhow::anyhow!("failed to install rustls ring crypto provider: {e:?}"))?;

    let settings = Settings::from_env()?;

    backend::observability::init()?;

    let production = backend::observability::is_production();
    validate_cookie_security(&settings, production)?;
    if production && settings.initial_admin_user_test_session {
        anyhow::bail!(
            "refusing to start: initial_admin_user_test_session is enabled under WORSHIP_PRODUCTION or RUST_ENV=production"
        );
    }

    let demodata_scenario = demodata::Scenario::parse(settings.demodata.as_deref())?;
    demodata::validate_environment(production, demodata_scenario)?;

    let static_dir = std::fs::canonicalize(settings.static_dir.as_str())
        .with_context(|| format!("static_dir {:?} could not be resolved", settings.static_dir))?
        .to_string_lossy()
        .into_owned();
    let installer_service = Data::new(backend::installers::InstallerService::start_download());

    let cookie_config = Data::new(settings.cookie_config());
    let impersonation_config = Data::new(settings.impersonation_config());
    let otp_config = Data::new(settings.otp_config());

    let mail_service = MailService::new(
        settings.gmail_from.clone(),
        Credentials::new(
            settings.gmail_from.clone(),
            settings.gmail_app_password.clone(),
        ),
    )?;

    // DB setup and OIDC provider discovery (HTTPS) run in parallel so we reach
    // `HttpServer::bind` sooner. Cloud Run's startup check fails if the process
    // has not opened `PORT` in time, even with `HOST=0.0.0.0`.
    let (db, oidc_inner) = tokio::try_join!(
        async {
            let db = Arc::new(
                database::Database::connect(
                    &settings.db_address,
                    &settings.db_namespace,
                    &settings.db_database,
                    settings.db_username.as_deref(),
                    settings.db_password.as_deref(),
                )
                .await?,
            );
            db.migrate(settings.db_migration_path.as_str())
                .await
                .context("database migration failed")?;
            if !settings.impersonation_enabled {
                backend::auth::impersonation::purge_all(db.as_ref())
                    .await
                    .map_err(|e| anyhow::anyhow!("impersonation cleanup failed: {e}"))?;
            }
            Result::<_, anyhow::Error>::Ok(db)
        },
        oidc::build_clients(&settings)
    )?;
    let oidc_clients_arc = Arc::new(oidc_inner);

    backend::resources::profile_picture::migrate_legacy_pictures(
        db.as_ref(),
        settings.profile_picture_dir.clone(),
        settings.blob_dir.clone(),
    )
    .await
    .map_err(|e| anyhow::anyhow!("profile picture migration failed: {e}"))?;

    if let Some(scenario) = demodata_scenario {
        demodata::seed(db.as_ref(), scenario)
            .await
            .context("demodata seeding failed")?;
    }

    let user_service = UserServiceHandle::build(db.clone());
    let session_service = SessionServiceHandle::build(db.clone());
    let profile_picture_service = ProfilePictureServiceHandle::build(
        db.clone(),
        settings.profile_picture_dir.clone(),
        settings.blob_dir.clone(),
    );

    if let Some(email) = settings.initial_admin_user_email.as_ref() {
        let (admin, created_initial_admin) = if let Some(user) = user_service
            .get_user_by_email(email)
            .await
            .context("failed to look up initial admin user by email")?
        {
            info!(
                "Initial admin user already exists ({}), not creating: {}",
                user.id, user.email
            );
            (user, false)
        } else {
            let admin = user_service
                .create_user(User {
                    id: String::new(),
                    email: email.to_owned(),
                    role: UserRole::Admin,
                    created_at: Utc::now(),
                    has_profile_picture: false,
                    has_uploaded_profile_picture: false,
                })
                .await
                .context("failed to create admin user")?;
            info!(
                "Created admin user {} with email: {}",
                admin.id, admin.email
            );
            (admin, true)
        };

        if settings.initial_admin_user_test_session {
            if created_initial_admin {
                let session = session_service
                    .create_session(Session::admin(admin, settings.session_ttl_seconds as i64))
                    .await
                    .context("failed to create a test session for the admin user")?;
                info!(
                    "Created a test session {} for the admin user. DO NOT USE THIS IN PRODUCTION",
                    session.id,
                );
            } else {
                info!("Initial admin user was not created on this run, not creating test session");
            }
        }
    }

    let oidc_provider_ids = oidc_clients_arc.registered_provider_ids();
    let oidc_clients = Data::new(oidc_clients_arc);

    info!(
        event = "startup",
        host = %settings.host,
        port = settings.port,
        cookie_secure = settings.cookie_secure,
        session_ttl_seconds = settings.session_ttl_seconds,
        impersonation_enabled = settings.impersonation_enabled,
        otp_ttl_seconds = settings.otp_ttl_seconds,
        otp_allow_self_signup = settings.otp_allow_self_signup,
        otp_max_attempts = settings.otp_max_attempts,
        auth_rate_limit_rps = settings.auth_rate_limit_rps,
        auth_rate_limit_burst = settings.auth_rate_limit_burst,
        api_rate_limit_rps = settings.api_rate_limit_rps,
        api_rate_limit_burst = settings.api_rate_limit_burst,
        blob_upload_max_bytes = settings.blob_upload_max_bytes,
        blob_dir = %settings.blob_dir,
        profile_picture_dir = %settings.profile_picture_dir,
        production = production,
        static_dir = %static_dir,
        oidc_providers = ?oidc_provider_ids,
        "backend starting"
    );

    let blob_service = BlobServiceHandle::build(db.clone(), settings.blob_dir.clone())?;
    let collection_service = CollectionServiceHandle::build(db.clone());
    let media_asset_service = MediaAssetServiceHandle::build(db.clone(), &settings);
    media_asset_service
        .ensure_directories()
        .await
        .context("failed to initialize media asset storage directories")?;
    let media_processing = Arc::new(
        backend::resources::media::processing::MediaProcessingHandle::build(
            db.clone(),
            &settings,
            media_asset_service.clone(),
        ),
    );
    let media_service = MediaServiceHandle::build(
        db.clone(),
        media_asset_service.clone(),
        media_processing.clone(),
    );
    let reconciliation_asset = media_asset_service.clone();
    let reconciliation_interval = settings.media_reconciliation_interval_seconds;
    tokio::spawn(async move {
        let interval = std::time::Duration::from_secs(reconciliation_interval.max(60));
        loop {
            let extra = std::collections::HashSet::new();
            if let Err(err) = reconciliation_asset
                .reconcile_abandoned_staging(&extra)
                .await
            {
                tracing::warn!(error = %err, "media staging reconciliation failed");
            }
            if let Err(err) = reconciliation_asset.reconcile_orphan_assets().await {
                tracing::warn!(error = %err, "orphaned media asset reconciliation failed");
            }
            tokio::time::sleep(interval).await;
        }
    });
    let extra = std::collections::HashSet::new();
    if let Err(err) = media_asset_service
        .reconcile_abandoned_staging(&extra)
        .await
    {
        tracing::warn!(error = %err, "initial media staging reconciliation failed");
    }
    if let Err(err) = media_asset_service.reconcile_orphan_assets().await {
        tracing::warn!(error = %err, "initial orphaned media asset reconciliation failed");
    }
    let song_service = SongServiceHandle::build(db.clone());
    let setlist_service = SetlistService::new(SurrealSetlistRepo::new(db.clone()), db.clone());
    let team_service = TeamServiceHandle::build(db.clone());
    let invitation_service = InvitationServiceHandle::build(db.clone());
    let message_room_service = MessageRoomService::new(db.clone());
    let mcp_gateway = Data::new(McpGateway::new(
        song_service.clone(),
        setlist_service.clone(),
        collection_service.clone(),
        team_service.clone(),
        &settings.public_base_url,
    ));
    let mcp_oauth = McpOauthConfig::new(settings.public_base_url.clone())
        .context("invalid MCP OAuth public origin")?;
    let mcp_enabled = !production || mcp_oauth.issuer() != "http://127.0.0.1:5173";
    if production && mcp_enabled && !mcp_oauth.issuer().starts_with("https://") {
        anyhow::bail!("PUBLIC_BASE_URL must use HTTPS in production");
    }
    if !mcp_enabled {
        tracing::warn!("MCP disabled: configure PUBLIC_BASE_URL to enable it");
    }
    let mcp_oauth_config = Data::new(mcp_oauth);
    let db_data = Data::from(db);

    let docs_settings = settings.clone();
    let profile_picture_limits = Data::new(settings.profile_picture_limits());
    let cover_upload_limits = Data::new(settings.cover_upload_limits());
    let media_asset_upload_limits = settings.media_asset_upload_limits();

    HttpServer::new(move || {
        App::new()
            .wrap(backend::request_id::RequestId)
            .wrap(backend::http_audit::HttpAudit::new(db_data.clone()))
            .wrap(Compat::new(TracingLogger::<
                backend::request_id::WorshipRootSpan,
            >::new()))
            .app_data(backend::error::json_config())
            .app_data(db_data.clone())
            .app_data(Data::new(mail_service.clone()))
            .app_data(Data::new(blob_service.clone()))
            .app_data(Data::new(profile_picture_service.clone()))
            .app_data(profile_picture_limits.clone())
            .app_data(cover_upload_limits.clone())
            .app_data(Data::new(collection_service.clone()))
            .app_data(Data::new(media_service.clone()))
            .app_data(Data::new(media_asset_service.clone()))
            .app_data(Data::new(media_processing.clone()))
            .app_data(Data::new(song_service.clone()))
            .app_data(Data::new(setlist_service.clone()))
            .app_data(Data::new(team_service.clone()))
            .app_data(Data::new(invitation_service.clone()))
            .app_data(Data::new(message_room_service.clone()))
            .app_data(installer_service.clone())
            .app_data(Data::new(user_service.clone()))
            .app_data(Data::new(session_service.clone()))
            .app_data(oidc_clients.clone())
            .app_data(cookie_config.clone())
            .app_data(impersonation_config.clone())
            .app_data(otp_config.clone())
            .app_data(mcp_gateway.clone())
            .app_data(mcp_oauth_config.clone())
            .service(auth::rest::scope(
                settings.auth_rate_limit_rps,
                settings.auth_rate_limit_burst,
            ))
            .configure(|cfg| {
                if mcp_enabled {
                    backend::mcp::configure_oauth(
                        cfg,
                        settings.auth_rate_limit_rps,
                        settings.auth_rate_limit_burst,
                        settings.api_rate_limit_rps,
                        settings.api_rate_limit_burst,
                    );
                    cfg.service(backend::mcp::endpoint_scope(
                        settings.api_rate_limit_rps,
                        settings.api_rate_limit_burst,
                    ));
                }
            })
            .service(docs::rest::scope(docs_settings.clone()))
            .service(resources::rest::scope(
                settings.blob_upload_max_bytes,
                settings.avatar_upload_max_bytes,
                media_asset_upload_limits,
                settings.api_rate_limit_rps,
                settings.api_rate_limit_burst,
            ))
            .service(frontend::rest::scope(&static_dir))
    })
    .bind((settings.host.clone(), settings.port))?
    .run()
    .await
    .context("server exited unexpectedly")
}

fn validate_cookie_security(settings: &Settings, production: bool) -> AnyResult<()> {
    if production && !settings.cookie_secure {
        anyhow::bail!(
            "refusing to start: COOKIE_SECURE must be true under WORSHIP_PRODUCTION or RUST_ENV=production"
        );
    }

    if !settings.cookie_secure {
        tracing::warn!(
            "COOKIE_SECURE=false: authentication cookies may be sent over HTTP; use only for local HTTP development"
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_cookie_security;
    use backend::settings::Settings;

    #[test]
    fn production_requires_secure_cookies() {
        let insecure_settings = Settings {
            cookie_secure: false,
            ..Settings::default()
        };
        let error = validate_cookie_security(&insecure_settings, true).unwrap_err();
        assert!(error.to_string().contains("COOKIE_SECURE"));

        let secure_settings = Settings {
            cookie_secure: true,
            ..Settings::default()
        };
        assert!(validate_cookie_security(&secure_settings, true).is_ok());
    }

    #[test]
    fn insecure_cookies_remain_allowed_outside_production() {
        let settings = Settings {
            cookie_secure: false,
            ..Settings::default()
        };
        assert!(validate_cookie_security(&settings, false).is_ok());
    }
}
