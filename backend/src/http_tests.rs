//! Phase 4: HTTP-layer tests using `actix_web::test`.
//!
//! Tests are grouped into slices matching the implementation roadmap:
//! - Slice 4A: test harness helpers (this module's top-level helpers)
//! - Slice 4B: auth middleware (BLC-AUTH-001, BLC-AUTH-002)
//! - Slice 4C: OpenAPI endpoint (BLC-DOCS-001)
//! - Slice 4D: HTTP contract — invalid path IDs + idempotent DELETE (BLC-HTTP-001, BLC-HTTP-002)
//! - Slice 4E: user admin gates (BLC-USER-005, BLC-USER-006, BLC-USER-007, BLC-USER-009)
//! - Slice 4F: session admin gates (BLC-SESS-003, BLC-SESS-004, BLC-SESS-005, BLC-SESS-006, BLC-SESS-009)
//! - Slice 4G: list pagination HTTP validation (BLC-LP-004 through BLC-LP-010)
//! - Slice 4H: monitoring / HTTP audit logs (BLC-MON-002 through BLC-MON-004)
//! - API rate limit (**BLC-HTTP-004**), song ACL / upsert (**BLC-SONG-002**, **BLC-SONG-018**), blob create (**BLC-BLOB-005**)
//!
//! # Middleware error note
//!
//! `actix_web::test::call_service` panics when the service returns `Err` instead of
//! `Ok(ServiceResponse)`. In production actix-web converts middleware errors via
//! `ResponseError::error_response()` at the server boundary, but the test harness
//! does not do this automatically. The `call_status!` macro handles both `Ok` and `Err`
//! cases so tests that exercise `RequireUser` / `RequireAdmin` do not panic.

use std::sync::Arc;

use actix_web::middleware::Compat;
use actix_web::web::Data;
use actix_web::{App, test};
use anyhow::Result as AnyResult;
use shared::user::{Session, SessionClientInfo, SessionDeviceType};

use crate::database::Database;
use crate::docs;
use crate::resources;
use crate::resources::User;
use crate::settings::{CookieConfig, CoverUploadLimits, ProfilePictureLimits, Settings};
use crate::test_helpers::{create_song_with_title, create_user, session_service, test_db};

// ─── Slice 4A: test harness helpers ──────────────────────────────────────────

/// Build an `actix_web::App` wired with all resource services and the docs scope.
///
/// Takes `Arc<Database>` by value so no lifetime is captured, allowing
/// `actix_web::test::init_service` (which requires `'static`) to work.
///
/// The app does **not** include `auth::rest::scope()` (needs OIDC clients) or
/// `frontend::rest::scope()` (needs a static file directory on disk).
pub(crate) fn build_app(
    db: Arc<Database>,
) -> App<
    impl actix_web::dev::ServiceFactory<
        actix_web::dev::ServiceRequest,
        Config = (),
        Response = actix_web::dev::ServiceResponse,
        Error = actix_web::Error,
        InitError = (),
    >,
> {
    build_app_with_api_limits(db, 50, 200, None)
}

/// Same as [`build_app`] but with configurable `/api/v1` per-IP rate limits.
fn build_app_with_api_limits(
    db: Arc<Database>,
    api_rate_limit_rps: u64,
    api_rate_limit_burst: u32,
    media_settings: Option<Settings>,
) -> App<
    impl actix_web::dev::ServiceFactory<
        actix_web::dev::ServiceRequest,
        Config = (),
        Response = actix_web::dev::ServiceResponse,
        Error = actix_web::Error,
        InitError = (),
    >,
> {
    use crate::resources::media::service::MediaServiceHandle;
    use crate::test_helpers::{
        blob_service, collection_service, invitation_service, media_asset_service,
        media_processing, session_service, setlist_service, song_service, team_service,
        user_service,
    };

    let blob_dir = std::env::temp_dir()
        .join(format!(
            "worshipviewer_http_tests_blobs_{}",
            uuid::Uuid::new_v4()
        ))
        .to_string_lossy()
        .into_owned();
    let profile_picture_dir = std::env::temp_dir()
        .join(format!(
            "worshipviewer_http_tests_profile_pictures_{}",
            uuid::Uuid::new_v4()
        ))
        .to_string_lossy()
        .into_owned();
    let test_settings = media_settings.unwrap_or_else(|| {
        let media_staging_dir = std::env::temp_dir()
            .join(format!(
                "worshipviewer_http_tests_media_staging_{}",
                uuid::Uuid::new_v4()
            ))
            .to_string_lossy()
            .into_owned();
        let media_final_dir = std::env::temp_dir()
            .join(format!(
                "worshipviewer_http_tests_media_final_{}",
                uuid::Uuid::new_v4()
            ))
            .to_string_lossy()
            .into_owned();
        Settings {
            media_staging_dir,
            media_final_dir,
            profile_picture_dir,
            ..Settings::default()
        }
    });
    std::fs::create_dir_all(&test_settings.media_staging_dir)
        .expect("create test media staging directory");
    std::fs::create_dir_all(&test_settings.media_final_dir)
        .expect("create test media final directory");
    let media_asset_limits = test_settings.media_asset_upload_limits();
    let media_asset_svc = media_asset_service(&db, &test_settings);
    let media_processing_handle = media_processing(&db, &test_settings, media_asset_svc.clone());
    let media_svc = MediaServiceHandle::build(
        db.clone(),
        media_asset_svc.clone(),
        media_processing_handle.clone(),
    );
    let profile_picture_svc = crate::resources::profile_picture::ProfilePictureServiceHandle::build(
        db.clone(),
        test_settings.profile_picture_dir.clone(),
    );
    let cookie_cfg = Data::new(CookieConfig {
        name: "sso_session".into(),
        secure: false,
        session_ttl_seconds: 3600,
        post_login_path: "/".into(),
    });

    App::new()
        .wrap(crate::request_id::RequestId)
        .wrap(crate::http_audit::HttpAudit::new(Data::from(db.clone())))
        .wrap(Compat::new(tracing_actix_web::TracingLogger::<
            crate::request_id::WorshipRootSpan,
        >::new()))
        .app_data(Data::from(db.clone()))
        .app_data(Data::new(crate::installers::InstallerService::unavailable(
            "test-version",
        )))
        .app_data(Data::new(blob_service(&db, blob_dir)))
        .app_data(Data::new(profile_picture_svc))
        .app_data(Data::new(collection_service(&db)))
        .app_data(Data::new(media_svc))
        .app_data(Data::new(crate::resources::room::MessageRoomService::new(
            db.clone(),
        )))
        .app_data(Data::new(media_asset_svc))
        .app_data(Data::new(media_processing_handle))
        .app_data(Data::new(song_service(&db)))
        .app_data(Data::new(setlist_service(&db)))
        .app_data(Data::new(team_service(&db)))
        .app_data(Data::new(invitation_service(&db)))
        .app_data(Data::new(user_service(&db)))
        .app_data(Data::new(session_service(&db)))
        .app_data(Data::new(ProfilePictureLimits {
            max_bytes: 2 * 1024 * 1024,
        }))
        .app_data(Data::new(CoverUploadLimits {
            max_bytes: 20 * 1024 * 1024,
        }))
        .app_data(cookie_cfg)
        .app_data(Data::new(test_settings.impersonation_config()))
        .app_data(crate::error::json_config())
        .configure(|cfg| crate::mcp::configure_oauth(cfg, 1000, 1000, 1000, 1000))
        .service(docs::rest::scope(Settings::default()))
        .service(
            actix_web::web::scope("/auth")
                .service(crate::auth::rest::current_impersonation)
                .service(crate::auth::rest::stop_impersonation),
        )
        .service(resources::rest::scope(
            20 * 1024 * 1024,
            2 * 1024 * 1024,
            media_asset_limits,
            api_rate_limit_rps,
            api_rate_limit_burst,
        ))
}

mod profile_picture_http {
    use actix_web::{http::StatusCode, test};

    use crate::http_tests::{build_app_with_api_limits, create_session_token};
    use crate::resources::profile_picture::{ProfilePictureFileType, ProfilePictureServiceHandle};
    use crate::settings::Settings;
    use crate::test_helpers::{create_user, test_db};

    #[tokio::test]
    async fn authenticated_user_can_fetch_another_users_picture() {
        let db = test_db().await.expect("test database");
        let owner = create_user(&db, "picture-owner@test.local")
            .await
            .expect("picture owner");
        let viewer = create_user(&db, "picture-viewer@test.local")
            .await
            .expect("picture viewer");
        let storage_dir = tempfile::tempdir().expect("picture storage directory");
        let profile_dir = storage_dir.path().join("profile-pictures");
        let profile_dir = profile_dir.to_string_lossy().into_owned();
        let pictures = ProfilePictureServiceHandle::build(db.clone(), profile_dir.clone());
        let expected = b"picture bytes";
        pictures
            .store_uploaded(&owner.id, ProfilePictureFileType::Png, 1, 1, expected)
            .await
            .expect("store picture");

        let settings = Settings {
            media_staging_dir: storage_dir
                .path()
                .join("media-staging")
                .to_string_lossy()
                .into_owned(),
            media_final_dir: storage_dir
                .path()
                .join("media-final")
                .to_string_lossy()
                .into_owned(),
            profile_picture_dir: profile_dir,
            ..Settings::default()
        };
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            1000,
            1000,
            Some(settings),
        ))
        .await;
        let token = create_session_token(&db, viewer)
            .await
            .expect("viewer session token");
        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/profile-pictures/{}", owner.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get("content-type").unwrap(), "image/png");
        assert_eq!(test::read_body(response).await.as_ref(), expected);
    }
}

async fn create_session_token(db: &Arc<Database>, user: User) -> AnyResult<String> {
    let session = session_service(db)
        .create_session(Session::new(user, 3600))
        .await?;
    Ok(session.id)
}

macro_rules! call_status {
    ($app:expr, $req:expr) => {{
        use actix_web::dev::Service as _;
        match $app.call($req.to_request()).await {
            Ok(response) => response.status(),
            Err(error) => error.as_response_error().status_code(),
        }
    }};
}

mod audio_samples_http {
    use actix_web::{http::StatusCode, test, web::Data};

    use crate::http_tests::{build_app, create_session_token};
    use crate::resources::audio_samples::AudioSamples;
    use crate::test_helpers::{create_user, test_db};

    #[tokio::test]
    async fn authenticated_audio_sample_endpoint_serves_cue_bank_wav_and_mp3_samples() {
        let db = test_db().await.expect("test database");
        let user = create_user(&db, "audio-samples@test.local")
            .await
            .expect("test user");
        let token = create_session_token(&db, user)
            .await
            .expect("session token");
        let directory = tempfile::tempdir().expect("sample mount");
        let app = test::init_service(
            build_app(db).app_data(Data::new(AudioSamples::new(directory.path()))),
        )
        .await;

        for (path, bytes) in [
            ("cue/cues.cuebank", b"CUEB runtime cue".as_slice()),
            ("click/click_hard.wav", b"RIFF runtime click"),
            ("pad/tonic_01_warm.wav", b"RIFF runtime pad"),
            ("pad/tonic_01_warm.mp3", b"ID3 runtime pad"),
        ] {
            let path = directory.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }

        let cue_bank_response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/api/v1/audio-samples/cue-bank")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(cue_bank_response.status(), StatusCode::OK);
        assert_eq!(
            cue_bank_response.headers().get("content-type").unwrap(),
            "application/octet-stream"
        );
        assert_eq!(
            test::read_body(cue_bank_response).await,
            &b"CUEB runtime cue"[..]
        );

        for (category, id) in [("click", "hard"), ("pad", "warm")] {
            let request = test::TestRequest::get()
                .uri(&format!("/api/v1/audio-samples/{category}/{id}"))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request();
            let response = test::call_service(&app, request).await;
            assert_eq!(response.status(), StatusCode::OK, "{category}/{id}");
            assert_eq!(
                response.headers().get("content-type").unwrap(),
                "audio/wav",
                "{category}/{id} content type"
            );
            assert!(test::read_body(response).await.starts_with(b"RIFF"));
        }

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/api/v1/audio-samples/pad/warm?format=mp3")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "audio/mpeg"
        );
        assert_eq!(test::read_body(response).await, &b"ID3 runtime pad"[..]);
    }

    #[tokio::test]
    async fn audio_sample_endpoints_reject_unknown_and_missing_files() {
        let db = test_db().await.expect("test database");
        let user = create_user(&db, "audio-samples-unknown@test.local")
            .await
            .expect("test user");
        let token = create_session_token(&db, user)
            .await
            .expect("session token");
        let directory = tempfile::tempdir().expect("sample mount");
        let app = test::init_service(
            build_app(db).app_data(Data::new(AudioSamples::new(directory.path()))),
        )
        .await;
        std::fs::create_dir(directory.path().join("cue")).unwrap();
        std::fs::write(directory.path().join("cue/not-a-cue.wav"), b"unlisted").unwrap();

        for url in [
            "/api/v1/audio-samples/cue/not-a-cue",
            "/api/v1/audio-samples/click/hard",
            "/api/v1/audio-samples/cue-bank",
        ] {
            let request = test::TestRequest::get()
                .uri(url)
                .insert_header(("Authorization", format!("Bearer {token}")));
            assert_eq!(call_status!(app, request), StatusCode::NOT_FOUND, "{url}");
        }
    }
}

mod room_http {
    use actix_web::{http::StatusCode, test};
    use shared::{
        room::{CreateRoom, RoomSourceType},
        room_message::{
            MessageRoomCredentials, MessageRoomJoin, MessageRoomReplay, MessageRoomSummary,
        },
    };

    use crate::http_tests::{build_app, create_session_token};
    use crate::test_helpers::{TeamFixture, create_song_with_title, test_db};

    macro_rules! response_status {
        ($app:expr, $request:expr) => {{
            use actix_web::dev::Service as _;
            match $app.call($request).await {
                Ok(response) => response.status(),
                Err(error) => error.as_response_error().status_code(),
            }
        }};
    }

    fn create_request(team_id: String, source: Option<String>) -> CreateRoom {
        CreateRoom {
            team_id,
            name: Some("Immutable room".into()),
            source_type: source.as_ref().map(|_| RoomSourceType::Song),
            source_id: source,
        }
    }

    #[actix_web::test]
    async fn authenticated_room_link_allows_any_signed_in_user_and_replays_captured_content() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let song = create_song_with_title(&db, &fixture.writer, "Captured hymn")
            .await
            .unwrap();
        let writer_token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let outsider_token = create_session_token(&db, fixture.non_member.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app(db.clone())).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/rooms")
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .set_json(create_request(
                fixture.shared_team_id.clone(),
                Some(song.id.clone()),
            ))
            .to_request();
        let created: MessageRoomSummary = test::call_and_read_body_json(&app, request).await;
        assert_eq!(created.song_count, 1);
        assert_eq!(created.name, "Immutable room");

        let request = test::TestRequest::get()
            .uri("/api/v1/rooms?page=0&page_size=20")
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .to_request();
        let rooms: Vec<MessageRoomSummary> = test::call_and_read_body_json(&app, request).await;
        assert!(rooms.iter().any(|room| room.id == created.id));

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/rooms/{}/join", created.id))
            .insert_header(("Authorization", format!("Bearer {outsider_token}")))
            .set_json(MessageRoomJoin {
                resume_credential: None,
            })
            .to_request();
        let first: MessageRoomCredentials = test::call_and_read_body_json(&app, request).await;

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/rooms/{}/join", created.id))
            .insert_header(("Authorization", format!("Bearer {outsider_token}")))
            .set_json(MessageRoomJoin {
                resume_credential: Some(first.resume_credential.clone()),
            })
            .to_request();
        let resumed: MessageRoomCredentials = test::call_and_read_body_json(&app, request).await;
        assert_eq!(resumed.visit_id, first.visit_id);
        assert_ne!(resumed.connection_ticket, first.connection_ticket);

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/rooms/{}/history?epoch=1&sequence=0",
                created.id
            ))
            .insert_header(("Authorization", format!("Bearer {outsider_token}")))
            .insert_header(("x-room-resume", first.resume_credential.clone()))
            .to_request();
        let replay: MessageRoomReplay = test::call_and_read_body_json(&app, request).await;
        assert!(replay.history.is_empty());
        assert_eq!(replay.room.items[0].song.data.titles[0], "Captured hymn");

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/rooms/{}/join", created.id))
            .set_json(MessageRoomJoin {
                resume_credential: None,
            })
            .to_request();
        assert_eq!(response_status!(app, request), StatusCode::UNAUTHORIZED);

        let guest_token = create_session_token(&db, fixture.guest.clone())
            .await
            .unwrap();
        let request = test::TestRequest::post()
            .uri("/api/v1/rooms")
            .insert_header(("Authorization", format!("Bearer {guest_token}")))
            .set_json(create_request(fixture.shared_team_id.clone(), None))
            .to_request();
        assert_eq!(response_status!(app, request), StatusCode::NOT_FOUND);

        let request = test::TestRequest::post()
            .uri("/api/v1/rooms/invite/join")
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .set_json(MessageRoomJoin {
                resume_credential: None,
            })
            .to_request();
        assert_eq!(response_status!(app, request), StatusCode::NOT_FOUND);
        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/rooms/{}/queue", created.id))
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .to_request();
        assert_eq!(response_status!(app, request), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn only_team_editors_can_delete_and_deletion_revokes_room_access() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let writer_token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let guest_token = create_session_token(&db, fixture.guest.clone())
            .await
            .unwrap();
        let outsider_token = create_session_token(&db, fixture.non_member.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app(db)).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/rooms")
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .set_json(create_request(fixture.shared_team_id, None))
            .to_request();
        let created: MessageRoomSummary = test::call_and_read_body_json(&app, request).await;

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/rooms/{}/join", created.id))
            .insert_header(("Authorization", format!("Bearer {outsider_token}")))
            .set_json(MessageRoomJoin {
                resume_credential: None,
            })
            .to_request();
        let credentials: MessageRoomCredentials =
            test::call_and_read_body_json(&app, request).await;

        let request = test::TestRequest::delete()
            .uri(&format!("/api/v1/rooms/{}", created.id))
            .insert_header(("Authorization", format!("Bearer {guest_token}")))
            .to_request();
        assert_eq!(response_status!(app, request), StatusCode::NOT_FOUND);

        let request = test::TestRequest::delete()
            .uri(&format!("/api/v1/rooms/{}", created.id))
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::NO_CONTENT
        );

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/rooms/{}/join", created.id))
            .insert_header(("Authorization", format!("Bearer {outsider_token}")))
            .set_json(MessageRoomJoin {
                resume_credential: Some(credentials.resume_credential),
            })
            .to_request();
        assert_eq!(response_status!(app, request), StatusCode::NOT_FOUND);
    }
}

mod auth_middleware {
    use super::*;
    use actix_web::http::StatusCode;

    /// BLC-AUTH-001: missing Authorization header returns 401.
    #[actix_web::test]
    async fn blc_auth_001_no_auth_header_returns_401() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get().uri("/api/v1/songs");
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// BLC-AUTH-001: Authorization: Basic abc (wrong scheme) returns 401.
    #[actix_web::test]
    async fn blc_auth_001_basic_scheme_returns_401() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", "Basic abc"));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// BLC-AUTH-001: empty Authorization header value returns 401.
    #[actix_web::test]
    async fn blc_auth_001_empty_auth_header_returns_401() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", ""));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// BLC-AUTH-002: completely invalid Bearer token returns 401.
    #[actix_web::test]
    async fn blc_auth_002_invalid_bearer_token_returns_401() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", "Bearer totallyinvalidtoken"));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// BLC-AUTH-002: deleted session ID returns 401.
    #[actix_web::test]
    async fn blc_auth_002_deleted_session_returns_401() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "auth-deleted@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        // Delete the session before using it.
        session_service(&db).delete_session(&token).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    #[actix_web::test]
    async fn expired_session_returns_401_and_row_remains() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "auth-expired@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        db.db
            .query(
                r"
LET $sid = type::record('session', $id);
UPDATE $sid SET expires_at = time::now() - 1h;
RETURN (SELECT id FROM ONLY $sid).id != NONE;
",
            )
            .bind(("id", token.clone()))
            .await
            .unwrap()
            .take::<Vec<bool>>(2)
            .unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);

        let still_there: bool = db
            .db
            .query("RETURN (SELECT id FROM ONLY type::record('session', $id)).id != NONE")
            .bind(("id", token.clone()))
            .await
            .unwrap()
            .take::<Vec<bool>>(0)
            .unwrap()
            .into_iter()
            .next()
            .unwrap_or(false);
        assert!(
            still_there,
            "expired session row must remain until explicitly deleted"
        );
    }

    /// BLC-AUTH-001: valid Bearer token is accepted (passes through to resource, not 401).
    #[actix_web::test]
    async fn blc_auth_001_valid_bearer_token_passes_auth() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "auth-valid@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_ne!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }
}

// ─── Slice 4C: OpenAPI endpoint ───────────────────────────────────────────────

#[cfg(test)]
mod openapi_endpoint {
    use super::*;
    use actix_web::http::StatusCode;

    /// BLC-DOCS-001: GET /api/docs/openapi.json without auth returns 200 and valid JSON.
    #[actix_web::test]
    async fn blc_docs_001_openapi_without_auth_returns_200() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/docs/openapi.json")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = test::read_body(resp).await;
        let _parsed: serde_json::Value =
            serde_json::from_slice(&body).expect("response is valid JSON");
    }

    /// BLC-DOCS-001: GET /api/docs/openapi.json with auth header still returns 200.
    #[actix_web::test]
    async fn blc_docs_001_openapi_with_auth_still_200() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "docs-auth@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/docs/openapi.json")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-DOCS-003: `/auth/login` and `/auth/callback` declare query parameters as `in: query`.
    #[actix_web::test]
    async fn blc_docs_003_auth_params_are_query() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/docs/openapi.json")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let login = &body["paths"]["/auth/login"]["get"];
        let params = login["parameters"].as_array().expect("login parameters");
        for p in params {
            assert_eq!(p["in"], "query", "login param: {p:?}");
        }
        let names: Vec<_> = params.iter().filter_map(|p| p["name"].as_str()).collect();
        assert!(names.contains(&"redirect_to"));

        let cb = &body["paths"]["/auth/callback"]["get"];
        let cb_params = cb["parameters"].as_array().expect("callback parameters");
        for p in cb_params {
            assert_eq!(p["in"], "query", "callback param: {p:?}");
        }
        let cb_names: Vec<_> = cb_params
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(cb_names.contains(&"code"));
        assert!(cb_names.contains(&"state"));
    }

    /// BLC-DOCS-001: GET /api/v1/docs/openapi.json (wrong prefix) returns 404.
    #[actix_web::test]
    async fn blc_docs_001_wrong_path_returns_404() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "docs-wrong@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/docs/openapi.json")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::NOT_FOUND);
    }
}

/// Public `GET /api/v1/about` (no session).
#[cfg(test)]
mod about_endpoint {
    use super::*;
    use actix_web::http::StatusCode;

    #[actix_web::test]
    async fn get_api_v1_about_without_auth_returns_200() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get().uri("/api/v1/about").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["service"], "worshipviewer-backend");
        assert!(body["version"].as_str().is_some());
        assert!(body.get("git_commit").is_some());
        assert!(body["production"].is_boolean());
    }
}

#[cfg(test)]
mod installers_endpoint {
    use super::*;
    use actix_web::http::StatusCode;

    #[actix_web::test]
    async fn get_installers_without_auth_returns_unavailable_manifest_for_empty_cache() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/api/v1/installers")
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(body["version"], "test-version");
        assert_eq!(body["status"], "unavailable");
        assert_eq!(body["installers"], serde_json::json!([]));
    }

    #[actix_web::test]
    async fn unavailable_installer_download_returns_not_found_without_auth() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/api/v1/installers/windows-x64-nsis/download")
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

/// BLC-DOCS-002: OpenAPI documents `Problem` and uses `application/problem+json` for 4xx/5xx bodies.
#[cfg(test)]
mod openapi_problem_schema {
    use crate::settings::Settings;

    #[test]
    fn blc_docs_002_openapi_problem_and_problem_json() {
        let openapi = crate::docs::openapi_document(&Settings::default());
        let v = serde_json::to_value(openapi).expect("openapi serializes to JSON");
        let schemas = v["components"]["schemas"]
            .as_object()
            .expect("components.schemas");
        assert!(
            schemas.contains_key("Problem"),
            "components.schemas must include Problem"
        );

        let paths = v["paths"].as_object().expect("paths");
        let problem = schemas
            .get("Problem")
            .expect("Problem schema")
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("Problem.properties");
        assert!(
            !problem.contains_key("error"),
            "Problem schema must not include legacy `error` property"
        );

        for (path, path_item) in paths {
            // OAuth and MCP protocol errors use their protocol-specific error formats
            // (`error`/`error_description` or a WWW-Authenticate challenge), not Problem JSON.
            if path == "/mcp" || path.starts_with("/oauth/") {
                continue;
            }
            let path_item = path_item.as_object().expect("path item");
            for method in ["get", "put", "post", "delete", "patch"] {
                let Some(op) = path_item.get(method) else {
                    continue;
                };
                let responses = op["responses"].as_object();
                let Some(responses) = responses else {
                    continue;
                };
                for (status, resp) in responses {
                    let Ok(code) = status.parse::<u16>() else {
                        continue;
                    };
                    if !(400..600).contains(&code) {
                        continue;
                    }
                    let content = &resp["content"];
                    assert!(
                        content.is_object(),
                        "{path} {method} {status}: missing content object"
                    );
                    assert!(
                        content.get("application/problem+json").is_some(),
                        "{path} {method} {status}: expected application/problem+json"
                    );
                    let schema_ref = &content["application/problem+json"]["schema"]["$ref"];
                    let ok = schema_ref.as_str().is_some_and(|r| r.ends_with("/Problem"));
                    assert!(
                        ok,
                        "{path} {method} {status}: schema $ref should point to Problem, got {schema_ref:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn blc_docs_004_openapi_schema_property_keys_are_snake_case() {
        let openapi = crate::docs::openapi_document(&Settings::default());
        let v = serde_json::to_value(openapi).expect("openapi serializes to JSON");
        fn check(value: &serde_json::Value, ctx: &str) {
            match value {
                serde_json::Value::Object(map) => {
                    if let Some(props) = map.get("properties").and_then(|p| p.as_object()) {
                        for (key, child) in props {
                            assert!(
                                key.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                                    && key.chars().all(|c| c.is_ascii_lowercase()
                                        || c.is_ascii_digit()
                                        || c == '_'),
                                "{ctx}: property key {key:?} must be snake_case ASCII",
                            );
                            check(child, &format!("{ctx}.{key}"));
                        }
                    }
                    for (k, child) in map {
                        check(child, &format!("{ctx}/{k}"));
                    }
                }
                serde_json::Value::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        check(item, &format!("{ctx}[{i}]"));
                    }
                }
                _ => {}
            }
        }
        if let Some(schemas) = v["components"]["schemas"].as_object() {
            for (name, schema) in schemas {
                check(schema, &format!("components.schemas.{name}"));
            }
        }
    }
}

// ─── Slice 4D: HTTP contract ──────────────────────────────────────────────────

#[cfg(test)]
mod http_contract {
    use super::*;
    use actix_web::http::StatusCode;

    async fn authed_token(db: &Arc<Database>, email: &str) -> String {
        let user = create_user(db, email).await.unwrap();
        create_session_token(db, user).await.unwrap()
    }

    /// BLC-HTTP-001: wrong-table prefix in song ID returns 400.
    #[actix_web::test]
    async fn blc_http_001_wrong_table_prefix_song_returns_400() {
        let db = test_db().await.unwrap();
        let token = authed_token(&db, "http-contract-a@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs/blob:wrongtable")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// BLC-HTTP-001: wrong-table prefix in setlist ID returns 400.
    #[actix_web::test]
    async fn blc_http_001_wrong_table_prefix_setlist_returns_400() {
        let db = test_db().await.unwrap();
        let token = authed_token(&db, "http-contract-b@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::delete()
            .uri("/api/v1/setlists/collection:x")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// BLC-HTTP-001: traversal-shaped blob IDs are rejected before delete lookup.
    #[actix_web::test]
    async fn blc_http_001_blob_delete_rejects_traversal_id() {
        let db = test_db().await.unwrap();
        let token = authed_token(&db, "http-contract-blob-delete@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::delete()
            .uri("/api/v1/blobs/blob..unsafe")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// Table prefix form (`table:id`) is rejected with 400 at the HTTP edge.
    #[actix_web::test]
    async fn blc_http_001_table_prefix_form_returns_400() {
        let db = test_db().await.unwrap();
        let token = authed_token(&db, "http-contract-c@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs/song:validid")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// BLC-HTTP-001: plain ID (no table prefix) is accepted (not 400).
    #[actix_web::test]
    async fn blc_http_001_plain_id_not_400() {
        let db = test_db().await.unwrap();
        let token = authed_token(&db, "http-contract-d@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs/plainid")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_ne!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// BLC-HTTP-002: DELETE existing song, repeat DELETE returns 404.
    #[actix_web::test]
    async fn blc_http_002_idempotent_delete_second_returns_404() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "http-del@test.local").await.unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();
        let song = create_song_with_title(&db, &user, "DeleteMe")
            .await
            .unwrap();
        let song_id = song.id.clone();

        let app = test::init_service(build_app(db.clone())).await;

        let first = test::TestRequest::delete()
            .uri(&format!("/api/v1/songs/{song_id}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let first_resp = test::call_service(&app, first).await;
        assert_eq!(first_resp.status(), StatusCode::NO_CONTENT);

        let second = test::TestRequest::delete()
            .uri(&format!("/api/v1/songs/{song_id}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let second_resp = test::call_service(&app, second).await;
        assert_eq!(second_resp.status(), StatusCode::NOT_FOUND);
    }

    /// BLC-HTTP-002: DELETE non-existent song ID returns 404.
    #[actix_web::test]
    async fn blc_http_002_delete_nonexistent_returns_404() {
        let db = test_db().await.unwrap();
        let token = authed_token(&db, "http-del-ne@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::delete()
            .uri("/api/v1/songs/nonexistentsongid123")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }
}

#[cfg(test)]
mod api_rate_limit_http {
    use super::*;
    use actix_web::http::StatusCode;

    /// BLC-HTTP-004: when the per-IP API limit is exceeded, **429** includes **`Retry-After`** and **`X-RateLimit-*`** headers.
    #[actix_web::test]
    async fn blc_http_004_rate_limit_429_includes_headers() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "api-ratelimit@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app_with_api_limits(db, 1, 1, None)).await;
        let uri = "/api/v1/songs";
        let req1 = test::TestRequest::get()
            .uri(uri)
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp1 = test::call_service(&app, req1).await;
        assert_eq!(resp1.status(), StatusCode::OK);
        let req2 = test::TestRequest::get()
            .uri(uri)
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp2 = test::call_service(&app, req2).await;
        assert_eq!(resp2.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(resp2.headers().get("retry-after").is_some());
        assert!(resp2.headers().get("x-ratelimit-limit").is_some());
    }
}

// ─── Slice 4E: user admin gates ───────────────────────────────────────────────

#[cfg(test)]
mod user_admin_gates {
    use super::*;
    use actix_web::cookie::Cookie;
    use actix_web::http::StatusCode;
    use actix_web::http::header::SET_COOKIE;
    use serde_json::json;
    use surrealdb::types::SurrealValue;

    async fn make_admin(db: &Arc<Database>, email: &str) -> (User, String) {
        use crate::test_helpers::user_service;
        use shared::user::Role;
        let mut raw = User::new(email);
        raw.role = Role::Admin;
        let admin = user_service(db).create_user(raw).await.unwrap();
        let token = create_session_token(db, admin.clone()).await.unwrap();
        (admin, token)
    }

    /// BLC-USER-005, BLC-MCP-AUTH-008: GET /users/me remains reachable with MCP enabled.
    #[actix_web::test]
    async fn blc_user_005_get_me_returns_own_user() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "me-user@test.local").await.unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["id"], user.id);
        assert_eq!(body["email"], user.email);
    }

    /// BLC-USER-005: `User` JSON omits audit metrics; `GET /users/me/metrics` returns them.
    #[actix_web::test]
    async fn blc_user_005_me_response_omits_metrics_get_metrics_ok() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "me-metrics-split@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;

        let req_me = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let body: serde_json::Value = test::call_and_read_body_json(&app, req_me).await;
        let obj = body.as_object().expect("user object");
        assert!(!obj.contains_key("request_count"));
        assert!(!obj.contains_key("last_used_at"));

        let req_m = test::TestRequest::get()
            .uri("/api/v1/users/me/metrics")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let m: serde_json::Value = test::call_and_read_body_json(&app, req_m).await;
        assert!(m.get("request_count").is_some());
        assert!(m.get("last_used_at").is_some());
    }

    /// BLC-USER-005: two different users each see their own record via /users/me.
    #[actix_web::test]
    async fn blc_user_005_different_users_see_own_record() {
        let db = test_db().await.unwrap();
        let user_a = create_user(&db, "me-a@test.local").await.unwrap();
        let user_b = create_user(&db, "me-b@test.local").await.unwrap();
        let token_a = create_session_token(&db, user_a.clone()).await.unwrap();
        let token_b = create_session_token(&db, user_b.clone()).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;

        let req_a = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token_a}")))
            .to_request();
        let resp_a: serde_json::Value = test::call_and_read_body_json(&app, req_a).await;
        assert_eq!(resp_a["id"], user_a.id);

        let req_b = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token_b}")))
            .to_request();
        let resp_b: serde_json::Value = test::call_and_read_body_json(&app, req_b).await;
        assert_eq!(resp_b["id"], user_b.id);
    }

    /// Raw token (no Bearer prefix) on GET /users/me returns 401 — only `Bearer <token>` is accepted.
    #[actix_web::test]
    async fn blc_user_006_raw_token_on_me_returns_401() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "raw-token@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", token.clone()));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// Bearer token (with prefix) on GET /users/me returns 200.
    #[actix_web::test]
    async fn blc_user_006b_bearer_token_on_me_returns_200() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "bearer-token@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::OK);
    }

    /// BLC-USER-007: non-admin GET /users returns 403.
    #[actix_web::test]
    async fn blc_user_007_non_admin_get_users_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "nonadmin-lu@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-USER-007: non-admin POST /users returns 403.
    #[actix_web::test]
    async fn blc_user_007_non_admin_post_users_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "nonadmin-cu@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::post()
            .uri("/api/v1/users")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(json!({"email": "new@test.local"}).to_string());
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-USER-007: non-admin DELETE /users/{id} returns 403.
    #[actix_web::test]
    async fn blc_user_007_non_admin_delete_user_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "nonadmin-du@test.local").await.unwrap();
        let other = create_user(&db, "nonadmin-du-other@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::delete()
            .uri(&format!("/api/v1/users/{}", other.id))
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-USER-007: non-admin GET /users/{id} returns 403.
    #[actix_web::test]
    async fn blc_user_007_non_admin_get_user_by_id_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "nonadmin-gu@test.local").await.unwrap();
        let other = create_user(&db, "nonadmin-gu-other@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/users/{}", other.id))
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-USER-007: admin GET /users returns 200.
    #[actix_web::test]
    async fn blc_user_007_admin_get_users_returns_200() {
        let db = test_db().await.unwrap();
        let (_, token) = make_admin(&db, "admin-lu@test.local").await;

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-USER-009: admin GET /users/{id} returns 200.
    #[actix_web::test]
    async fn blc_user_009_admin_get_user_by_id_returns_200() {
        let db = test_db().await.unwrap();
        let (_, token) = make_admin(&db, "admin-gu@test.local").await;
        let other = create_user(&db, "target-user@test.local").await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/users/{}", other.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-USER-007: admin POST /users with valid email returns 201.
    #[actix_web::test]
    async fn blc_user_007_admin_create_user_returns_201() {
        let db = test_db().await.unwrap();
        let (_, token) = make_admin(&db, "admin-post@test.local").await;

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::post()
            .uri("/api/v1/users")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(json!({"email": "newly-created@test.local"}).to_string())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    fn impersonation_settings() -> Settings {
        Settings {
            impersonation_enabled: true,
            ..Settings::default()
        }
    }

    fn response_cookie(response: &actix_web::dev::ServiceResponse, name: &str) -> Cookie<'static> {
        response
            .headers()
            .get_all(SET_COOKIE)
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| Cookie::parse(value.to_owned()).ok())
            .find(|cookie| cookie.name() == name && !cookie.value().is_empty())
            .map(Cookie::into_owned)
            .unwrap_or_else(|| panic!("response did not set {name}"))
    }

    fn response_cookie_any(
        response: &actix_web::dev::ServiceResponse,
        name: &str,
    ) -> Cookie<'static> {
        response
            .headers()
            .get_all(SET_COOKIE)
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| Cookie::parse(value.to_owned()).ok())
            .find(|cookie| cookie.name() == name)
            .map(Cookie::into_owned)
            .unwrap_or_else(|| panic!("response did not include {name}"))
    }

    /// The support session is server-backed, actor-bound, and applies the target's subject ACL.
    #[actix_web::test]
    async fn impersonation_start_subject_context_and_stop() {
        let db = test_db().await.unwrap();
        let (admin, admin_token) = make_admin(&db, "imp-admin@test.local").await;
        let target = create_user(&db, "imp-target@test.local").await.unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(impersonation_settings()),
        ))
        .await;

        let start = test::TestRequest::post()
            .uri(&format!("/api/v1/users/{}/impersonation", target.id))
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .to_request();
        let start_response = test::call_service(&app, start).await;
        assert_eq!(start_response.status(), StatusCode::CREATED);
        let imp_cookie = response_cookie(&start_response, "wv_impersonation");
        assert!(imp_cookie.http_only().unwrap_or(false));
        assert_eq!(
            imp_cookie.same_site(),
            Some(actix_web::cookie::SameSite::Lax)
        );
        let started: serde_json::Value = test::read_body_json(start_response).await;
        assert_eq!(started["subject"]["id"], target.id);

        let me = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .cookie(Cookie::new("sso_session", admin_token.clone()))
            .cookie(imp_cookie.clone())
            .to_request();
        let me_response = test::call_service(&app, me).await;
        let me_request_id = me_response
            .headers()
            .get("x-request-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let me_body: serde_json::Value = test::read_body_json(me_response).await;
        assert_eq!(me_body["id"], target.id);

        #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
        struct AuditIdentity {
            user: Option<surrealdb::types::RecordId>,
            actor_user: Option<surrealdb::types::RecordId>,
            impersonation: Option<surrealdb::types::RecordId>,
        }
        let mut audit_response = db
            .db
            .query(
                "SELECT user, actor_user, impersonation FROM http_request_audit WHERE request_id = $id LIMIT 1",
            )
            .bind(("id", me_request_id))
            .await
            .unwrap();
        let audit: Option<AuditIdentity> = audit_response.take(0).unwrap();
        let audit = audit.expect("impersonated request audit row");
        assert_eq!(
            audit.user.as_ref().map(crate::database::record_id_string),
            Some(target.id.clone())
        );
        assert_eq!(
            audit
                .actor_user
                .as_ref()
                .map(crate::database::record_id_string),
            Some(admin.id.clone())
        );
        assert_eq!(
            audit
                .impersonation
                .as_ref()
                .map(crate::database::record_id_string),
            started["impersonation_id"].as_str().map(str::to_owned)
        );

        let current = test::TestRequest::get()
            .uri("/auth/impersonation/current")
            .cookie(Cookie::new("sso_session", admin_token.clone()))
            .cookie(imp_cookie.clone())
            .to_request();
        let current_body: serde_json::Value = test::call_and_read_body_json(&app, current).await;
        assert_eq!(current_body["active"], true);
        assert_eq!(current_body["subject"]["id"], target.id);
        assert!(current_body.get("credential").is_none());

        // Browser impersonation state never changes a bearer-token request.
        let bearer_me = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .cookie(imp_cookie.clone())
            .to_request();
        let bearer_body: serde_json::Value = test::call_and_read_body_json(&app, bearer_me).await;
        assert_eq!(bearer_body["id"], admin.id);

        let admin_only = test::TestRequest::get()
            .uri("/api/v1/users")
            .cookie(Cookie::new("sso_session", admin_token.clone()))
            .cookie(imp_cookie.clone());
        assert_eq!(call_status!(app, admin_only), StatusCode::FORBIDDEN);

        let current_session = test::TestRequest::get()
            .uri("/api/v1/users/me/sessions/current")
            .cookie(Cookie::new("sso_session", admin_token.clone()))
            .cookie(imp_cookie.clone());
        assert_eq!(call_status!(app, current_session), StatusCode::NOT_FOUND);

        let other = create_user(&db, "imp-other-actor@test.local")
            .await
            .unwrap();
        let other_token = create_session_token(&db, other).await.unwrap();
        let wrong_actor_stop = test::TestRequest::post()
            .uri("/auth/impersonation/stop")
            .cookie(Cookie::new("sso_session", other_token))
            .cookie(imp_cookie.clone())
            .to_request();
        assert_eq!(
            test::call_service(&app, wrong_actor_stop).await.status(),
            StatusCode::NO_CONTENT
        );
        let still_current = test::TestRequest::get()
            .uri("/auth/impersonation/current")
            .cookie(Cookie::new("sso_session", admin_token.clone()))
            .cookie(imp_cookie.clone())
            .to_request();
        let still_current_body: serde_json::Value =
            test::call_and_read_body_json(&app, still_current).await;
        assert_eq!(still_current_body["active"], true);

        let stop = test::TestRequest::post()
            .uri("/auth/impersonation/stop")
            .cookie(Cookie::new("sso_session", admin_token.clone()))
            .cookie(imp_cookie)
            .to_request();
        let stop_response = test::call_service(&app, stop).await;
        assert_eq!(stop_response.status(), StatusCode::NO_CONTENT);
        let cleared = response_cookie_any(&stop_response, "wv_impersonation");
        assert!(cleared.value().is_empty());

        let admin_me = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .cookie(Cookie::new("sso_session", admin_token))
            .to_request();
        let admin_body: serde_json::Value = test::call_and_read_body_json(&app, admin_me).await;
        assert_eq!(admin_body["id"], admin.id);
    }

    #[actix_web::test]
    async fn impersonation_requires_admin_and_missing_target_is_not_created() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "imp-nonadmin@test.local").await.unwrap();
        let user_token = create_session_token(&db, user).await.unwrap();
        let (admin, admin_token) = make_admin(&db, "imp-admin-missing@test.local").await;
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(impersonation_settings()),
        ))
        .await;

        let non_admin = test::TestRequest::post()
            .uri(&format!("/api/v1/users/{}/impersonation", admin.id))
            .insert_header(("Authorization", format!("Bearer {user_token}")));
        assert_eq!(call_status!(app, non_admin), StatusCode::FORBIDDEN);

        let missing = test::TestRequest::post()
            .uri("/api/v1/users/not-a-real-user/impersonation")
            .insert_header(("Authorization", format!("Bearer {admin_token}")));
        assert_eq!(call_status!(app, missing), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn disabled_impersonation_falls_back_to_primary_session_and_clears_cookie() {
        let db = test_db().await.unwrap();
        let (admin, admin_token) = make_admin(&db, "imp-admin-disabled@test.local").await;
        let target = create_user(&db, "imp-target-disabled@test.local")
            .await
            .unwrap();
        let (credential, record) =
            crate::auth::impersonation::create(&db, &admin_token, &admin.id, &target.id)
                .await
                .unwrap();
        let app = test::init_service(build_app(db.clone())).await;

        let me = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .cookie(Cookie::new("sso_session", admin_token))
            .cookie(Cookie::new("wv_impersonation", credential))
            .to_request();
        let response = test::call_service(&app, me).await;
        assert_eq!(response.status(), StatusCode::OK);
        let clear = response_cookie_any(&response, "wv_impersonation");
        assert!(clear.value().is_empty());
        let body: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(body["id"], admin.id);

        let remaining: Option<crate::auth::impersonation::ImpersonationRecord> =
            db.db.select(record.id).await.unwrap();
        assert!(
            remaining.is_some(),
            "startup purge owns record invalidation"
        );
        crate::auth::impersonation::purge_all(&db).await.unwrap();
    }

    #[actix_web::test]
    async fn impersonation_can_target_another_admin_without_changing_acl_rules() {
        let db = test_db().await.unwrap();
        let (_actor, actor_token) = make_admin(&db, "imp-admin-actor@test.local").await;
        let (target, _) = make_admin(&db, "imp-admin-subject@test.local").await;
        let app = test::init_service(build_app_with_api_limits(
            db,
            50,
            200,
            Some(impersonation_settings()),
        ))
        .await;

        let start = test::TestRequest::post()
            .uri(&format!("/api/v1/users/{}/impersonation", target.id))
            .insert_header(("Authorization", format!("Bearer {actor_token}")))
            .to_request();
        let start_response = test::call_service(&app, start).await;
        assert_eq!(start_response.status(), StatusCode::CREATED);
        let imp_cookie = response_cookie(&start_response, "wv_impersonation");
        let users = test::TestRequest::get()
            .uri("/api/v1/users")
            .cookie(Cookie::new("sso_session", actor_token))
            .cookie(imp_cookie)
            .to_request();
        assert_eq!(
            test::call_service(&app, users).await.status(),
            StatusCode::OK
        );
    }
}

// ─── Slice 4F: session admin gates ───────────────────────────────────────────

#[cfg(test)]
mod session_admin_gates {
    use super::*;
    use actix_web::http::StatusCode;

    async fn make_admin(db: &Arc<Database>, email: &str) -> (User, String) {
        use crate::test_helpers::user_service;
        use shared::user::Role;
        let mut raw = User::new(email);
        raw.role = Role::Admin;
        let admin = user_service(db).create_user(raw).await.unwrap();
        let token = create_session_token(db, admin.clone()).await.unwrap();
        (admin, token)
    }

    /// BLC-SESS-003: GET /users/me/sessions returns only own sessions.
    ///
    /// User A has 2 sessions; they should see exactly 2.
    #[actix_web::test]
    async fn blc_sess_003_get_my_sessions_returns_own_sessions() {
        let db = test_db().await.unwrap();
        let user_a = create_user(&db, "sess-a@test.local").await.unwrap();
        let user_b = create_user(&db, "sess-b@test.local").await.unwrap();

        let token_a1 = create_session_token(&db, user_a.clone()).await.unwrap();
        let _token_a2 = create_session_token(&db, user_a.clone()).await.unwrap();
        let _token_b1 = create_session_token(&db, user_b.clone()).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me/sessions")
            .insert_header(("Authorization", format!("Bearer {token_a1}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let sessions = body.as_array().expect("array");
        assert_eq!(sessions.len(), 2, "User A should see exactly 2 sessions");
        assert!(
            sessions
                .iter()
                .all(|session| session["client_info"].is_null())
        );
    }

    /// BLC-SESS-003: user with a single session sees exactly one entry.
    #[actix_web::test]
    async fn blc_sess_003_single_session_returns_one_entry() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "sess-one@test.local").await.unwrap();
        let session = Session::new(user, 3600).with_client_info(Some(SessionClientInfo {
            browser: Some("Chrome".into()),
            operating_system: Some("Windows".into()),
            device_type: Some(SessionDeviceType::Desktop),
        }));
        let token = session.id.clone();
        session_service(&db).create_session(session).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me/sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body.as_array().expect("array").len(), 1);
        assert_eq!(body[0]["client_info"]["browser"], "Chrome");
        assert_eq!(body[0]["client_info"]["operating_system"], "Windows");
        assert_eq!(body[0]["client_info"]["device_type"], "desktop");
    }

    /// BLC-SESS-003: `SessionBody` omits audit metrics; `GET /users/me/session/metrics` returns them.
    /// Current session is exposed as `GET /users/me/sessions/current` (credential on the wire).
    #[actix_web::test]
    async fn blc_sess_003_current_session_omits_metrics_get_metrics_ok() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "sess-metrics-split@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;

        let req_s = test::TestRequest::get()
            .uri("/api/v1/users/me/sessions/current")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let body: serde_json::Value = test::call_and_read_body_json(&app, req_s).await;
        let obj = body.as_object().expect("session object");
        assert!(!obj.contains_key("request_count"));
        assert!(!obj.contains_key("last_used_at"));

        let req_m = test::TestRequest::get()
            .uri("/api/v1/users/me/session/metrics")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let m: serde_json::Value = test::call_and_read_body_json(&app, req_m).await;
        assert!(m.get("request_count").is_some());
        assert!(m.get("last_used_at").is_some());
    }
    #[actix_web::test]
    async fn blc_sess_004_delete_own_session_succeeds() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "sess-del-own@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::delete()
            .uri(&format!("/api/v1/users/me/sessions/{token}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    }

    /// BLC-SESS-004: GET /users/me/sessions/{other_user_session} should return 404.
    ///
    #[actix_web::test]
    async fn blc_sess_004_get_other_users_session_via_me_returns_404() {
        let db = test_db().await.unwrap();
        let user_a = create_user(&db, "sess-scope-a@test.local").await.unwrap();
        let user_b = create_user(&db, "sess-scope-b@test.local").await.unwrap();
        let token_a = create_session_token(&db, user_a).await.unwrap();
        let token_b = create_session_token(&db, user_b).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/users/me/sessions/{token_b}"))
            .insert_header(("Authorization", format!("Bearer {token_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    /// BLC-SESS-005: non-admin GET /users/{other}/sessions returns 403.
    #[actix_web::test]
    async fn blc_sess_005_non_admin_get_other_sessions_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "nonadmin-gs@test.local").await.unwrap();
        let other = create_user(&db, "nonadmin-gs-other@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/users/{}/sessions", other.id))
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-SESS-005: non-admin POST /users/{other}/sessions returns 403.
    #[actix_web::test]
    async fn blc_sess_005_non_admin_create_other_session_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "nonadmin-cs@test.local").await.unwrap();
        let other = create_user(&db, "nonadmin-cs-other@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::post()
            .uri(&format!("/api/v1/users/{}/sessions", other.id))
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-SESS-006: admin GET /users/{other}/sessions returns 200.
    #[actix_web::test]
    async fn blc_sess_006_admin_get_other_sessions_returns_200() {
        let db = test_db().await.unwrap();
        let (_, admin_token) = make_admin(&db, "admin-gs@test.local").await;
        let other = create_user(&db, "admin-gs-other@test.local").await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/users/{}/sessions", other.id))
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-SESS-006: admin POST /users/{user_id}/sessions returns 201.
    #[actix_web::test]
    async fn blc_sess_006_admin_create_session_for_user_returns_201() {
        let db = test_db().await.unwrap();
        let (_, admin_token) = make_admin(&db, "admin-cs@test.local").await;
        let other = create_user(&db, "admin-cs-other@test.local").await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::post()
            .uri(&format!("/api/v1/users/{}/sessions", other.id))
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    /// BLC-SESS-006: admin DELETE /users/{user_id}/sessions/{id} returns 204.
    #[actix_web::test]
    async fn blc_sess_006_admin_delete_other_session_returns_204() {
        let db = test_db().await.unwrap();
        let (_, admin_token) = make_admin(&db, "admin-ds@test.local").await;
        let other = create_user(&db, "admin-ds-other@test.local").await.unwrap();
        let other_token = create_session_token(&db, other.clone()).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::delete()
            .uri(&format!(
                "/api/v1/users/{}/sessions/{}",
                other.id, other_token
            ))
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    }

    /// BLC-SESS-009: deleted session token on an authenticated route returns 401.
    #[actix_web::test]
    async fn blc_sess_009_deleted_session_token_returns_401() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "sess-del@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();

        session_service(&db).delete_session(&token).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }
}

// ─── Slice 4G: list pagination HTTP validation ───────────────────────────────

#[cfg(test)]
mod list_pagination {
    use super::*;
    use actix_web::http::StatusCode;

    async fn authed_user_and_token(db: &Arc<Database>, email: &str) -> (User, String) {
        let user = create_user(db, email).await.unwrap();
        let token = create_session_token(db, user.clone()).await.unwrap();
        (user, token)
    }

    /// BLC-LP-004: non-integer `page` query param returns 400.
    #[actix_web::test]
    async fn blc_lp_004_non_integer_page_returns_400() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp004a@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page=abc")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// BLC-LP-004: non-integer `page_size` returns 400.
    #[actix_web::test]
    async fn blc_lp_004_non_integer_page_size_returns_400() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp004b@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page_size=1.5")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// BLC-LP-004: valid integer page and page_size returns 200.
    #[actix_web::test]
    async fn blc_lp_004_valid_page_and_page_size_returns_200() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp004c@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page=0&page_size=10")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-LP-005: whitespace-only `q` treated same as absent (same result count as no q).
    #[actix_web::test]
    async fn blc_lp_005_whitespace_q_treated_as_absent() {
        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "lp005a@test.local").await;
        create_song_with_title(&db, &user, "Whitespace Test Song")
            .await
            .unwrap();

        let app = test::init_service(build_app(db.clone())).await;

        let no_q = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let no_q_resp: serde_json::Value = test::call_and_read_body_json(&app, no_q).await;

        let ws_q = test::TestRequest::get()
            .uri("/api/v1/songs?q=%20%20")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let ws_q_resp: serde_json::Value = test::call_and_read_body_json(&app, ws_q).await;

        assert_eq!(
            no_q_resp.as_array().expect("array").len(),
            ws_q_resp.as_array().expect("array").len(),
            "whitespace q should return same count as no q"
        );
    }

    /// BLC-LP-005: empty `q` treated same as absent.
    #[actix_web::test]
    async fn blc_lp_005_empty_q_treated_as_absent() {
        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "lp005b@test.local").await;
        create_song_with_title(&db, &user, "Empty Q Song")
            .await
            .unwrap();

        let app = test::init_service(build_app(db.clone())).await;

        let no_q = test::TestRequest::get()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let no_q_resp: serde_json::Value = test::call_and_read_body_json(&app, no_q).await;

        let empty_q = test::TestRequest::get()
            .uri("/api/v1/songs?q=")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let empty_q_resp: serde_json::Value = test::call_and_read_body_json(&app, empty_q).await;

        assert_eq!(
            no_q_resp.as_array().unwrap().len(),
            empty_q_resp.as_array().unwrap().len()
        );
    }

    /// page_size=0 is now rejected with 400 (BLC-LP-004a).
    #[actix_web::test]
    async fn blc_lp_006_page_size_zero_returns_400() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp006@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page_size=0")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "invalid_page_size");
    }

    /// BLC-LP-004b: page_size over 500 returns 400 with `invalid_page_size`.
    #[actix_web::test]
    async fn blc_lp_004b_page_size_over_max_returns_400_invalid_page_size() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp004b@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page_size=501")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "invalid_page_size");
    }

    /// BLC-LP-007: only `page` supplied (no page_size) returns 200.
    #[actix_web::test]
    async fn blc_lp_007_only_page_returns_200() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp007a@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page=0")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-LP-007: only `page_size` supplied (no page) returns 200.
    #[actix_web::test]
    async fn blc_lp_007_only_page_size_returns_200() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "lp007b@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page_size=5")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// BLC-LP-008: page beyond last returns 200 with empty array.
    #[actix_web::test]
    async fn blc_lp_008_page_beyond_last_returns_empty() {
        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "lp008@test.local").await;
        for i in 0..3 {
            create_song_with_title(&db, &user, &format!("LP008 Song {i}"))
                .await
                .unwrap();
        }

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page=999&page_size=10")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body.as_array().unwrap().is_empty());
    }

    /// BLC-LP-009: q filter applies before pagination — paginated matching subset returned.
    ///
    /// 3 songs match `q=matchtoken`; with `page_size=2&page=0` → 2 results,
    /// with `page_size=2&page=1` → 1 result.
    #[actix_web::test]
    async fn blc_lp_009_q_filter_applies_before_pagination() {
        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "lp009@test.local").await;

        for i in 0..3 {
            create_song_with_title(&db, &user, &format!("matchtoken LP009 Song {i}"))
                .await
                .unwrap();
        }
        for i in 0..2 {
            create_song_with_title(&db, &user, &format!("Other LP009 Song {i}"))
                .await
                .unwrap();
        }

        let app = test::init_service(build_app(db.clone())).await;

        let req = test::TestRequest::get()
            .uri("/api/v1/songs?q=matchtoken&page=0&page_size=2")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(
            resp.as_array().unwrap().len(),
            2,
            "page 0 of 3 matching with page_size=2 should return 2"
        );

        let req2 = test::TestRequest::get()
            .uri("/api/v1/songs?q=matchtoken&page=1&page_size=2")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp2: serde_json::Value = test::call_and_read_body_json(&app, req2).await;
        assert_eq!(
            resp2.as_array().unwrap().len(),
            1,
            "page 1 of 3 matching with page_size=2 should return 1"
        );
    }

    /// BLC-LP-010: list responses include a `Link` header with pagination relations.
    #[actix_web::test]
    async fn blc_lp_010_link_header_on_songs_list() {
        use actix_web::http::header::LINK;

        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "lp010@test.local").await;
        for i in 0..3 {
            create_song_with_title(&db, &user, &format!("LP010 Song {i}"))
                .await
                .unwrap();
        }

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/songs?page=0&page_size=1")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let link = resp
            .headers()
            .get(LINK)
            .expect("Link header")
            .to_str()
            .unwrap();
        assert!(
            link.contains("rel=\"next\"") || link.contains("rel=next"),
            "expected rel=next in Link, got {link:?}"
        );
    }
}

#[cfg(test)]
mod team_filter {
    use super::*;
    use actix_web::http::StatusCode;
    use actix_web::http::header::{HeaderName, LINK};
    use shared::api::ListQuery;
    use shared::collection::CreateCollection;
    use shared::setlist::CreateSetlist;
    use shared::song::CreateSong;

    use crate::test_helpers::{
        auth_ctx_for_user, collection_service, minimal_song_data, setlist_service,
        two_shared_teams_for_user,
    };

    async fn authed_user_and_token(db: &Arc<Database>, email: &str) -> (User, String) {
        let user = create_user(db, email).await.unwrap();
        let token = create_session_token(db, user.clone()).await.unwrap();
        (user, token)
    }

    fn total_count(resp: &actix_web::dev::ServiceResponse) -> u64 {
        resp.headers()
            .get(HeaderName::from_static("x-total-count"))
            .expect("X-Total-Count")
            .to_str()
            .expect("total count header")
            .parse()
            .expect("numeric total count")
    }

    async fn seed_team_filter_data(db: &Arc<Database>, user: &User) -> (String, String) {
        let (team_a, team_b) = two_shared_teams_for_user(db, user).await.expect("teams");
        let ctx = auth_ctx_for_user(db, user).await.expect("auth");

        let coll_svc = collection_service(db);
        let collection_a = coll_svc
            .create_collection_for_user(
                &ctx,
                CreateCollection {
                    owner: Some(team_a.clone()),
                    title: "Team A Collection".into(),
                    cover: "mysongs".into(),
                    songs: vec![],
                },
            )
            .await
            .expect("collection a");
        coll_svc
            .create_collection_for_user(
                &ctx,
                CreateCollection {
                    owner: Some(team_a.clone()),
                    title: "Team A Collection 2".into(),
                    cover: "mysongs".into(),
                    songs: vec![],
                },
            )
            .await
            .expect("collection a 2");
        let collection_b = coll_svc
            .create_collection_for_user(
                &ctx,
                CreateCollection {
                    owner: Some(team_b.clone()),
                    title: "Team B Collection".into(),
                    cover: "mysongs".into(),
                    songs: vec![],
                },
            )
            .await
            .expect("collection b");

        let song_svc = crate::test_helpers::song_service(db);
        for (collection, title) in [
            (collection_a.id.as_str(), "Team A Song 1"),
            (collection_a.id.as_str(), "Team A Song 2"),
            (collection_b.id.as_str(), "Team B Song"),
        ] {
            let mut data = minimal_song_data();
            data.titles = vec![title.to_string()];
            song_svc
                .create_song_for_user(
                    &ctx,
                    CreateSong {
                        collection: collection.to_string(),
                        not_a_song: false,
                        blobs: vec![],
                        data,
                    },
                )
                .await
                .expect("song");
        }

        let setlist_svc = setlist_service(db);
        for (owner, title) in [
            (team_a.as_str(), "Team A Setlist 1"),
            (team_a.as_str(), "Team A Setlist 2"),
            (team_b.as_str(), "Team B Setlist"),
        ] {
            setlist_svc
                .create_setlist_for_user(
                    &ctx,
                    CreateSetlist {
                        owner: Some(owner.to_string()),
                        title: title.into(),
                        items: vec![],
                    },
                )
                .await
                .expect("setlist");
        }

        (team_a, team_b)
    }

    async fn assert_team_filter_for_endpoint(path: &str, owner_field: &str) {
        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "team-filter-owner@test.local").await;
        let (team_a, _) = seed_team_filter_data(&db, &user).await;
        let app = test::init_service(build_app(db.clone())).await;

        let req = test::TestRequest::get()
            .uri(&format!("{path}?team={team_a}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(total_count(&resp), 2);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let items = body.as_array().expect("array");
        assert_eq!(items.len(), 2);
        assert!(
            items
                .iter()
                .all(|item| item[owner_field].as_str() == Some(team_a.as_str())),
            "all returned items should belong to requested team"
        );
    }

    #[actix_web::test]
    async fn team_filter_limits_songs_to_requested_team() {
        assert_team_filter_for_endpoint("/api/v1/songs", "owner").await;
    }

    #[actix_web::test]
    async fn team_filter_limits_collections_to_requested_team() {
        assert_team_filter_for_endpoint("/api/v1/collections", "owner").await;
    }

    #[actix_web::test]
    async fn team_filter_limits_setlists_to_requested_team() {
        assert_team_filter_for_endpoint("/api/v1/setlists", "owner").await;
    }

    #[actix_web::test]
    async fn team_filter_link_header_preserves_team() {
        let db = test_db().await.unwrap();
        let (user, token) = authed_user_and_token(&db, "team-filter-link@test.local").await;
        let (team_a, _) = seed_team_filter_data(&db, &user).await;
        let app = test::init_service(build_app(db.clone())).await;

        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/songs?team={team_a}&page=0&page_size=1"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(total_count(&resp), 2);
        let link = resp
            .headers()
            .get(LINK)
            .expect("Link header")
            .to_str()
            .expect("link header string");
        assert!(link.contains(&format!("team={team_a}")), "got {link}");
    }

    #[actix_web::test]
    async fn team_filter_invalid_values_return_400() {
        let db = test_db().await.unwrap();
        let (_, token) = authed_user_and_token(&db, "team-filter-invalid@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;

        for uri in ["/api/v1/songs?team=", "/api/v1/songs?team=team:abc"] {
            let req = test::TestRequest::get()
                .uri(uri)
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request();
            let resp = test::call_service(&app, req).await;
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "uri {uri}");
            let body: serde_json::Value = test::read_body_json(resp).await;
            assert_eq!(body["code"], "invalid_request");
        }
    }

    #[actix_web::test]
    async fn team_filter_inaccessible_team_returns_empty_results() {
        let db = test_db().await.unwrap();
        let (owner, _) = authed_user_and_token(&db, "team-filter-access-owner@test.local").await;
        let (team_a, _) = seed_team_filter_data(&db, &owner).await;
        let (_, token) = authed_user_and_token(&db, "team-filter-access-other@test.local").await;
        let app = test::init_service(build_app(db.clone())).await;

        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/songs?team={team_a}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(total_count(&resp), 0);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body.as_array().expect("array").is_empty());
    }

    #[actix_web::test]
    async fn list_query_preserves_team_in_pagination_links() {
        assert_eq!(
            ListQuery::new()
                .with_team("abc")
                .with_page_size(1)
                .query_string_for_page(2),
            "page=2&page_size=1&team=abc"
        );
    }
}

#[cfg(test)]
mod monitoring_http {
    use super::*;
    use actix_web::http::StatusCode;
    use chrono::{Duration as ChronoDuration, NaiveDate, SecondsFormat, Utc};
    use serde::Deserialize;
    use std::time::Duration;
    use surrealdb::types::{Datetime, RecordId, SurrealValue};

    use shared::user::Role;

    async fn make_admin(db: &Arc<Database>, email: &str) -> (User, String) {
        let mut raw = User::new(email);
        raw.role = Role::Admin;
        let admin = crate::test_helpers::user_service(db)
            .create_user(raw)
            .await
            .unwrap();
        let token = create_session_token(db, admin.clone()).await.unwrap();
        (admin, token)
    }

    async fn wait_audit_row(db: &Arc<Database>, request_id: &str) {
        #[derive(Deserialize, SurrealValue)]
        struct CountRow {
            count: i64,
        }
        for _ in 0..100 {
            let mut r = db
                .db
                .query(
                    "SELECT count() AS count FROM http_request_audit WHERE request_id = $rid GROUP ALL",
                )
                .bind(("rid", request_id.to_string()))
                .await
                .expect("audit select");
            let counts: Vec<CountRow> = r.take(0).expect("take");
            if counts.first().map(|c| c.count).unwrap_or(0) > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("timeout waiting for http_request_audit row request_id={request_id}");
    }

    #[derive(Deserialize, SurrealValue)]
    struct AuditLinks {
        user: Option<RecordId>,
        session: Option<RecordId>,
    }

    async fn audit_links_for_request(
        db: &Arc<Database>,
        request_id: &str,
    ) -> (Option<String>, Option<String>) {
        let mut r = db
            .db
            .query("SELECT user, session FROM http_request_audit WHERE request_id = $rid LIMIT 1")
            .bind(("rid", request_id.to_string()))
            .await
            .expect("audit links");
        let row: Option<AuditLinks> = r.take(0).expect("take links");
        row.map(|x| {
            (
                x.user.as_ref().map(crate::database::record_id_string),
                x.session.as_ref().map(crate::database::record_id_string),
            )
        })
        .unwrap_or((None, None))
    }

    #[derive(Deserialize, SurrealValue)]
    struct AuditClient {
        client_origin: String,
        client_version: Option<String>,
    }

    async fn audit_client_for_request(
        db: &Arc<Database>,
        request_id: &str,
    ) -> (String, Option<String>) {
        let mut r = db
            .db
            .query(
                "SELECT client_origin, client_version FROM http_request_audit WHERE request_id = $rid LIMIT 1",
            )
            .bind(("rid", request_id.to_string()))
            .await
            .expect("audit client");
        let row: Option<AuditClient> = r.take(0).expect("take client");
        row.map(|x| (x.client_origin, x.client_version))
            .unwrap_or_else(|| ("unknown".to_string(), None))
    }

    fn yesterday() -> NaiveDate {
        Utc::now().date_naive() - ChronoDuration::days(1)
    }

    async fn seed_metric_audit(
        db: &Arc<Database>,
        request_id: &str,
        user_id: Option<&str>,
        date: NaiveDate,
        status_code: i64,
        duration_ms: i64,
    ) {
        let created_at = Datetime::from(
            date.and_hms_opt(12, 0, 0)
                .map(|t| chrono::DateTime::<Utc>::from_naive_utc_and_offset(t, Utc))
                .expect("valid seeded timestamp"),
        );
        let user_id = user_id.map(str::to_owned);
        let r = db
            .db
            .query(
                "CREATE http_request_audit SET request_id = $rid, method = 'GET', path = '/api/v1/songs', \
                 status_code = $status, duration_ms = $duration, \
                 user = IF $user_id = NONE THEN NONE ELSE type::record('user', $user_id) END, \
                 session = NONE, client_origin = 'unknown', client_version = NONE, created_at = $created_at",
            )
            .bind(("rid", request_id.to_string()))
            .bind(("status", status_code))
            .bind(("duration", duration_ms))
            .bind(("user_id", user_id))
            .bind(("created_at", created_at))
            .await
            .expect("seed metric audit");
        r.check().expect("seed metric audit statement ok");
    }

    async fn metrics_cache_count(db: &Arc<Database>, date: Option<NaiveDate>) -> u64 {
        #[derive(Deserialize, SurrealValue)]
        struct CountRow {
            count: u64,
        }
        let mut q = if date.is_some() {
            db.db
                .query("SELECT count() AS count FROM metrics WHERE date = $date GROUP ALL")
        } else {
            db.db
                .query("SELECT count() AS count FROM metrics GROUP ALL")
        };
        if let Some(date) = date {
            q = q.bind(("date", date.format("%Y-%m-%d").to_string()));
        }
        let mut r = q.await.expect("count metrics cache");
        let rows: Vec<CountRow> = r.take(0).expect("take metrics cache count");
        rows.into_iter().next().map(|row| row.count).unwrap_or(0)
    }

    async fn metrics_summary_count(
        db: &Arc<Database>,
        table: &str,
        date: Option<NaiveDate>,
    ) -> u64 {
        #[derive(Deserialize, SurrealValue)]
        struct CountRow {
            count: u64,
        }
        let mut q = if date.is_some() {
            db.db.query(format!(
                "SELECT count() AS count FROM {table} WHERE date = $date GROUP ALL"
            ))
        } else {
            db.db
                .query(format!("SELECT count() AS count FROM {table} GROUP ALL"))
        };
        if let Some(date) = date {
            q = q.bind(("date", date.format("%Y-%m-%d").to_string()));
        }
        let mut r = q.await.expect("count metrics summary");
        let rows: Vec<CountRow> = r.take(0).expect("take metrics summary count");
        rows.into_iter().next().map(|row| row.count).unwrap_or(0)
    }

    async fn delete_metric_audits(db: &Arc<Database>, request_ids: &[&str]) {
        for request_id in request_ids {
            let r = db
                .db
                .query("DELETE http_request_audit WHERE request_id = $rid")
                .bind(("rid", (*request_id).to_string()))
                .await
                .expect("delete metric audits");
            r.check().expect("delete metric audits statement ok");
        }
    }

    async fn seed_cached_metrics_day(db: &Arc<Database>, date: NaiveDate) {
        let window = serde_json::json!({
            "users": {
                "active": 0,
                "new": 0,
                "returning_users": 0,
                "retained": 0,
                "churned": 0,
                "net_growth": 0,
                "retention_rate": 0.0,
                "churn_rate": 0.0
            },
            "requests": {
                "total": 0,
                "successful": 0,
                "failed": 0,
                "client_error": 0,
                "server_error": 0,
                "error_rate": 0.0,
                "duration": {
                    "avg": 0.0,
                    "min": 0.0,
                    "max": 0.0,
                    "p95": 0.0,
                    "p99": 0.0,
                    "avg_success": 0.0,
                    "avg_failure": 0.0
                },
                "avg_per_user": 0.0,
                "median_per_user": 0.0,
                "p95_per_user": 0.0,
                "max_per_user": 0
            }
        });
        let date = date.format("%Y-%m-%d").to_string();
        let r = db
            .db
            .query(
                "LET $thing = type::record('metrics', $date);
                 UPSERT $thing SET date = $date, daily = $window, weekly = $window, monthly = $window;",
            )
            .bind(("date", date))
            .bind(("window", window))
            .await
            .expect("seed cached metrics");
        r.check().expect("seed cached metrics statement ok");
    }

    async fn get_metrics_json(
        db: Arc<Database>,
        token: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> serde_json::Value {
        let start_param = start
            .and_hms_opt(0, 0, 0)
            .map(|t| chrono::DateTime::<Utc>::from_naive_utc_and_offset(t, Utc))
            .expect("valid start timestamp")
            .to_rfc3339_opts(SecondsFormat::Secs, true)
            .replace(':', "%3A");
        let now = Utc::now();
        let end_param = if end >= now.date_naive() {
            now
        } else {
            end.and_hms_opt(23, 59, 59)
                .map(|t| chrono::DateTime::<Utc>::from_naive_utc_and_offset(t, Utc))
                .expect("valid end timestamp")
        }
        .to_rfc3339_opts(SecondsFormat::Secs, true)
        .replace(':', "%3A");
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/monitoring/metrics?start={start_param}&end={end_param}"
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let status = resp.status();
        if status != StatusCode::OK {
            let body = test::read_body(resp).await;
            panic!(
                "expected metrics status 200, got {status}: {}",
                String::from_utf8_lossy(&body)
            );
        }
        test::read_body_json(resp).await
    }

    /// `X-Worship-Client` is stored on the audit row (integration check).
    #[actix_web::test]
    async fn http_audit_persists_x_worship_client() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/docs/openapi.json")
            .insert_header((
                crate::client_attribution::X_WORSHIP_CLIENT,
                "worshipviewer-cli/9.8.7",
            ))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let rid = resp
            .headers()
            .get("x-request-id")
            .and_then(|h| h.to_str().ok())
            .expect("x-request-id")
            .to_string();
        wait_audit_row(&db, &rid).await;
        let (origin, version) = audit_client_for_request(&db, &rid).await;
        assert_eq!(origin, "cli");
        assert_eq!(version.as_deref(), Some("9.8.7"));
    }

    /// BLC-MON-004: unauthenticated GET /monitoring/http-audit-logs returns 401.
    #[actix_web::test]
    async fn blc_mon_004_unauthenticated_returns_401() {
        let db = test_db().await.unwrap();
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::get().uri("/api/v1/monitoring/http-audit-logs");
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// BLC-MON-004: non-admin GET /monitoring/http-audit-logs returns 403.
    #[actix_web::test]
    async fn blc_mon_004_non_admin_returns_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "mon-nonadmin@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/monitoring/http-audit-logs")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// BLC-MON-004: admin GET /monitoring/http-audit-logs returns 200 with pagination headers.
    #[actix_web::test]
    async fn blc_mon_004_admin_lists_returns_200() {
        let db = test_db().await.unwrap();
        let (_, token) = make_admin(&db, "mon-admin-list@test.local").await;
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/monitoring/http-audit-logs")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get("x-total-count").is_some());
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body.is_array());
    }

    /// BLC-MON-002: authenticated API request stores user and session links on the audit row.
    #[actix_web::test]
    async fn blc_mon_002_authenticated_request_populates_user_and_session() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "mon-audit-links@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let rid = resp
            .headers()
            .get("x-request-id")
            .and_then(|h| h.to_str().ok())
            .expect("x-request-id")
            .to_string();
        wait_audit_row(&db, &rid).await;
        let (u, s) = audit_links_for_request(&db, &rid).await;
        assert_eq!(u.as_deref(), Some(user.id.as_str()));
        assert_eq!(s.as_deref(), Some(token.as_str()));
    }

    /// Session deletion preserves historical links without keeping the credential valid.
    #[actix_web::test]
    async fn blc_mon_003_delete_session_preserves_session_link() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "mon-sess-del@test.local").await.unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let rid = resp
            .headers()
            .get("x-request-id")
            .and_then(|h| h.to_str().ok())
            .expect("x-request-id")
            .to_string();
        wait_audit_row(&db, &rid).await;

        let (_, session_link) = audit_links_for_request(&db, &rid).await;
        assert_eq!(session_link.as_deref(), Some(token.as_str()));

        // Simulate upgrading a database with the original cleanup event.
        db.db.query("DEFINE EVENT OVERWRITE http_request_audit_session_clear ON session WHEN $event = 'DELETE' THEN (UPDATE http_request_audit SET session = NONE WHERE session = $before.id);")
            .await.unwrap().check().unwrap();
        db.db
            .query(include_str!(
                "../db-migrations/20261202120000_remove_audit_session_cleanup.surql"
            ))
            .await
            .unwrap()
            .check()
            .unwrap();
        let (_, session_link) = audit_links_for_request(&db, &rid).await;
        assert_eq!(session_link.as_deref(), Some(token.as_str()));

        let del = test::TestRequest::delete()
            .uri(&format!("/api/v1/users/me/sessions/{}", token))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let del_resp = test::call_service(&app, del).await;
        assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);

        let (u, s) = audit_links_for_request(&db, &rid).await;
        assert_eq!(u.as_deref(), Some(user.id.as_str()));
        assert_eq!(s.as_deref(), Some(token.as_str()));
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::UNAUTHORIZED);
    }

    /// BLC-MON-003: deleting a user clears user links but preserves historical session links.
    #[actix_web::test]
    async fn blc_mon_003_delete_user_clears_user_link() {
        let db = test_db().await.unwrap();
        let target = create_user(&db, "mon-user-del@test.local").await.unwrap();
        let target_token = create_session_token(&db, target.clone()).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/users/me")
            .insert_header(("Authorization", format!("Bearer {target_token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let rid = resp
            .headers()
            .get("x-request-id")
            .and_then(|h| h.to_str().ok())
            .expect("x-request-id")
            .to_string();
        wait_audit_row(&db, &rid).await;

        let (_, admin_token) = make_admin(&db, "mon-admin-del@test.local").await;
        let del = test::TestRequest::delete()
            .uri(&format!("/api/v1/users/{}", target.id))
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .to_request();
        let del_resp = test::call_service(&app, del).await;
        assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);

        let (u, s) = audit_links_for_request(&db, &rid).await;
        assert!(u.is_none(), "user link cleared after user delete");
        assert_eq!(s.as_deref(), Some(target_token.as_str()));
    }

    /// GET /monitoring/metrics: non-admin receives 403.
    #[actix_web::test]
    async fn monitoring_metrics_non_admin_403() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "mon-metrics-nonadmin@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/monitoring/metrics?start=2026-04-01T00%3A00%3A00Z&end=2026-04-02T00%3A00%3A00Z")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::FORBIDDEN);
    }

    /// GET /monitoring/metrics: invalid date range returns 400.
    #[actix_web::test]
    async fn monitoring_metrics_invalid_window_400() {
        let db = test_db().await.unwrap();
        let (_, token) = make_admin(&db, "mon-metrics-badwin@test.local").await;
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::get()
            .uri("/api/v1/monitoring/metrics?start=2026-04-02T00%3A00%3A00Z&end=2026-04-01T00%3A00%3A00Z")
            .insert_header(("Authorization", format!("Bearer {token}")));
        assert_eq!(call_status!(app, req), StatusCode::BAD_REQUEST);
    }

    /// GET /monitoring/metrics: plain YYYY-MM-DD dates are accepted for both bounds.
    #[actix_web::test]
    async fn monitoring_metrics_date_only_query_works() {
        let db = test_db().await.unwrap();
        let day = yesterday();
        seed_metric_audit(&db, "seed-met-date-only", Some("u_date_only"), day, 200, 7).await;
        let (_, token) = make_admin(&db, "mon-metrics-date-only@test.local").await;
        let app = test::init_service(build_app(db)).await;
        let day = day.format("%Y-%m-%d").to_string();
        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/monitoring/metrics?start={day}&end={day}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let rows = body.as_array().expect("metrics array");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["date"], day);
    }

    /// GET /monitoring/metrics: rolling windows and request aggregates use seeded audit rows.
    #[actix_web::test]
    async fn monitoring_metrics_daily_weekly_monthly_seeded_audit() {
        let db = test_db().await.unwrap();
        let day = yesterday();
        seed_metric_audit(
            &db,
            "seed-met-prev-retained",
            Some("u_retained"),
            day - ChronoDuration::days(1),
            200,
            5,
        )
        .await;
        seed_metric_audit(&db, "seed-met-current-new-ok", Some("u_new"), day, 200, 10).await;
        seed_metric_audit(
            &db,
            "seed-met-current-new-client",
            Some("u_new"),
            day,
            404,
            30,
        )
        .await;
        seed_metric_audit(
            &db,
            "seed-met-current-returning-server",
            Some("u_retained"),
            day,
            500,
            50,
        )
        .await;
        seed_metric_audit(&db, "seed-met-current-anon-server", None, day, 503, 70).await;
        seed_metric_audit(
            &db,
            "seed-met-week-churn",
            Some("u_week_churn"),
            day - ChronoDuration::days(7),
            200,
            15,
        )
        .await;
        seed_metric_audit(
            &db,
            "seed-met-month-churn",
            Some("u_month_churn"),
            day - ChronoDuration::days(30),
            200,
            20,
        )
        .await;

        let (_, token) = make_admin(&db, "mon-metrics-seed@test.local").await;
        let body = get_metrics_json(db.clone(), &token, day, day).await;
        let row = &body.as_array().expect("metrics array")[0];
        assert_eq!(row["date"], day.format("%Y-%m-%d").to_string());
        let daily_users = &row["daily"]["users"];
        assert_eq!(daily_users["active"], 2);
        assert_eq!(daily_users["new"], 1);
        assert_eq!(daily_users["returning_users"], 1);
        assert_eq!(daily_users["retained"], 1);
        assert_eq!(daily_users["churned"], 0);
        assert_eq!(daily_users["net_growth"], 1);
        assert_eq!(daily_users["retention_rate"], 1.0);
        assert_eq!(daily_users["churn_rate"], 0.0);

        let daily_requests = &row["daily"]["requests"];
        assert_eq!(daily_requests["total"], 4);
        assert_eq!(daily_requests["successful"], 1);
        assert_eq!(daily_requests["failed"], 3);
        assert_eq!(daily_requests["client_error"], 1);
        assert_eq!(daily_requests["server_error"], 2);
        assert_eq!(daily_requests["error_rate"], 0.75);
        assert_eq!(daily_requests["duration"]["avg"], 40.0);
        assert_eq!(daily_requests["duration"]["min"], 10.0);
        assert_eq!(daily_requests["duration"]["max"], 70.0);
        assert_eq!(daily_requests["duration"]["p95"], 70.0);
        assert_eq!(daily_requests["duration"]["p99"], 70.0);
        assert_eq!(daily_requests["duration"]["avg_success"], 10.0);
        assert_eq!(daily_requests["duration"]["avg_failure"], 50.0);
        assert_eq!(daily_requests["avg_per_user"], 1.5);
        assert_eq!(daily_requests["median_per_user"], 1.5);
        assert_eq!(daily_requests["p95_per_user"], 2.0);
        assert_eq!(daily_requests["max_per_user"], 2);

        assert_eq!(row["weekly"]["users"]["active"], 2);
        assert_eq!(row["weekly"]["users"]["new"], 2);
        assert_eq!(row["weekly"]["users"]["churned"], 1);
        assert_eq!(row["monthly"]["users"]["active"], 3);
        assert_eq!(row["monthly"]["users"]["new"], 3);
        assert_eq!(row["monthly"]["users"]["churned"], 1);
    }

    /// GET /monitoring/metrics: cache hit returns persisted completed-day metrics.
    #[actix_web::test]
    async fn monitoring_metrics_cache_hit_uses_persisted_day() {
        let db = test_db().await.unwrap();
        let day = yesterday();
        seed_metric_audit(&db, "seed-cache-hit-1", Some("u_cache"), day, 200, 10).await;
        let (_, token) = make_admin(&db, "mon-metrics-cache-hit@test.local").await;

        let first = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(first[0]["daily"]["requests"]["total"], 1);
        assert_eq!(metrics_cache_count(&db, Some(day)).await, 1);

        seed_metric_audit(&db, "seed-cache-hit-2", Some("u_cache"), day, 200, 10).await;
        let second = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(second[0]["daily"]["requests"]["total"], 1);
        assert_eq!(metrics_cache_count(&db, Some(day)).await, 1);
    }

    /// GET /monitoring/metrics: partial cache miss fills only the requested completed days.
    #[actix_web::test]
    async fn monitoring_metrics_partial_cache_miss_fills_missing_days() {
        let db = test_db().await.unwrap();
        let day = yesterday() - ChronoDuration::days(3);
        let previous = day - ChronoDuration::days(1);
        seed_metric_audit(&db, "seed-partial-day", Some("u_partial"), day, 200, 10).await;
        seed_cached_metrics_day(&db, previous).await;
        let (_, token) = make_admin(&db, "mon-metrics-partial@test.local").await;

        assert_eq!(metrics_cache_count(&db, None).await, 1);

        let second = get_metrics_json(db.clone(), &token, previous, day).await;
        assert_eq!(second.as_array().expect("second metrics").len(), 2);
        assert_eq!(metrics_cache_count(&db, None).await, 2);
        assert_eq!(second[0]["date"], previous.format("%Y-%m-%d").to_string());
        assert_eq!(second[1]["date"], day.format("%Y-%m-%d").to_string());
    }

    /// GET /monitoring/metrics: no cached data only backfills the requested completed day.
    #[actix_web::test]
    async fn monitoring_metrics_no_cache_backfills_completed_day() {
        let db = test_db().await.unwrap();
        let day = yesterday() - ChronoDuration::days(3);
        seed_metric_audit(&db, "seed-no-cache", Some("u_no_cache"), day, 200, 10).await;
        let (_, token) = make_admin(&db, "mon-metrics-no-cache@test.local").await;

        assert_eq!(metrics_cache_count(&db, None).await, 0);
        let body = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(body.as_array().expect("metrics").len(), 1);
        assert_eq!(metrics_cache_count(&db, Some(day)).await, 1);
    }

    /// GET /monitoring/metrics: lazy backfill creates reusable internal summaries.
    #[actix_web::test]
    async fn monitoring_metrics_lazy_backfill_reuses_internal_summaries() {
        let db = test_db().await.unwrap();
        let day = yesterday() - ChronoDuration::days(4);
        seed_metric_audit(
            &db,
            "seed-summary-prev",
            Some("u_summary_prev"),
            day - ChronoDuration::days(1),
            200,
            5,
        )
        .await;
        seed_metric_audit(&db, "seed-summary-day-1", Some("u_summary_a"), day, 200, 10).await;
        seed_metric_audit(&db, "seed-summary-day-2", Some("u_summary_a"), day, 404, 30).await;
        seed_metric_audit(&db, "seed-summary-day-3", None, day, 500, 70).await;
        let (_, token) = make_admin(&db, "mon-metrics-summary@test.local").await;

        let first = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(first.as_array().expect("first metrics").len(), 1);
        assert_eq!(first[0]["daily"]["requests"]["total"], 3);
        #[derive(Deserialize, SurrealValue)]
        struct MetricsRequestDaySnapshot {
            total: i64,
            #[serde(default)]
            backfilled: bool,
        }
        let mut r = db
            .db
            .query("SELECT total, backfilled FROM metrics_request_day WHERE date = $date LIMIT 1")
            .bind(("date", day.format("%Y-%m-%d").to_string()))
            .await
            .expect("read backfilled summary");
        let row: Option<MetricsRequestDaySnapshot> = r.take(0).expect("take backfilled summary");
        let row = row.expect("backfilled summary row");
        assert_eq!(row.total, 3);
        assert!(row.backfilled);
        assert_eq!(
            metrics_summary_count(&db, "metrics_request_day", Some(day)).await,
            1
        );
        assert_eq!(
            metrics_summary_count(&db, "metrics_user_day", Some(day)).await,
            1
        );
        assert_eq!(
            metrics_summary_count(&db, "metrics_user_first_seen", None).await,
            3
        );
        assert_eq!(metrics_cache_count(&db, Some(day)).await, 1);

        delete_metric_audits(
            &db,
            &[
                "seed-summary-prev",
                "seed-summary-day-1",
                "seed-summary-day-2",
                "seed-summary-day-3",
            ],
        )
        .await;
        let r = db
            .db
            .query("DELETE metrics WHERE date = $date")
            .bind(("date", day.format("%Y-%m-%d").to_string()))
            .await
            .expect("delete public metrics row");
        r.check().expect("delete public metrics row statement ok");

        let second = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(second.as_array().expect("second metrics").len(), 1);
        assert_eq!(second[0]["daily"]["requests"]["total"], 3);
        assert_eq!(
            metrics_summary_count(&db, "metrics_request_day", Some(day)).await,
            1
        );
        assert_eq!(metrics_cache_count(&db, Some(day)).await, 1);
    }

    /// GET /monitoring/metrics: deployment-day partial summaries are ignored until raw backfill completes.
    #[actix_web::test]
    async fn monitoring_metrics_ignores_partial_live_summary_before_coverage() {
        let db = test_db().await.unwrap();
        let day = yesterday() - ChronoDuration::days(5);
        let coverage_start = day + ChronoDuration::days(1);

        seed_metric_audit(&db, "seed-deploy-day-1", Some("u_deploy"), day, 200, 10).await;
        seed_metric_audit(&db, "seed-deploy-day-2", Some("u_deploy"), day, 404, 20).await;
        seed_metric_audit(&db, "seed-deploy-day-3", None, day, 500, 30).await;

        let r = db
            .db
            .query(
                "LET $day = type::record('metrics_request_day', $date);
                 UPSERT $day SET date = $date, total = 1, successful = 1, failed = 0, client_error = 0, server_error = 0, duration_sum = 10, success_duration_sum = 10, success_duration_count = 1, failure_duration_sum = 0, failure_duration_count = 0, complete = true, version = 1, updated_at = time::now();
                 LET $state = type::record('metrics_summary_state', 'global');
                 UPSERT $state SET complete_from_date = $coverage_start, version = 1;",
            )
            .bind(("date", day.format("%Y-%m-%d").to_string()))
            .bind(("coverage_start", coverage_start.format("%Y-%m-%d").to_string()))
            .await
            .expect("seed partial summary");
        r.check().expect("seed partial summary statement ok");

        assert_eq!(
            metrics_summary_count(&db, "metrics_request_day", Some(day)).await,
            1
        );
        #[derive(Deserialize, SurrealValue)]
        struct CountRow {
            count: u64,
        }
        let mut raw_count = db
            .db
            .query(
                "SELECT count() AS count FROM http_request_audit \
                 WHERE created_at >= $start AND created_at < $end GROUP ALL",
            )
            .bind((
                "start",
                Datetime::from(
                    day.and_hms_opt(0, 0, 0)
                        .map(|t| chrono::DateTime::<Utc>::from_naive_utc_and_offset(t, Utc))
                        .expect("valid start timestamp"),
                ),
            ))
            .bind((
                "end",
                Datetime::from(
                    (day + ChronoDuration::days(1))
                        .and_hms_opt(0, 0, 0)
                        .map(|t| chrono::DateTime::<Utc>::from_naive_utc_and_offset(t, Utc))
                        .expect("valid end timestamp"),
                ),
            ))
            .await
            .expect("count raw audits");
        let raw_rows: Vec<CountRow> = raw_count.take(0).expect("take raw audit count");
        assert_eq!(raw_rows.first().map(|row| row.count).unwrap_or(0), 3);

        let (_, token) = make_admin(&db, "mon-metrics-deploy-day@test.local").await;

        let first = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(first.as_array().expect("first metrics").len(), 1);
        #[derive(Deserialize, SurrealValue)]
        struct MetricsRequestDaySnapshot {
            total: i64,
            #[serde(default)]
            backfilled: bool,
        }
        let mut r = db
            .db
            .query("SELECT total, backfilled FROM metrics_request_day WHERE date = $date LIMIT 1")
            .bind(("date", day.format("%Y-%m-%d").to_string()))
            .await
            .expect("read backfilled summary");
        let row: Option<MetricsRequestDaySnapshot> = r.take(0).expect("take backfilled summary");
        let row = row.expect("backfilled summary row");
        assert_eq!(row.total, 3);
        assert!(row.backfilled);
        assert_eq!(
            metrics_summary_count(&db, "metrics_request_day", Some(day)).await,
            1
        );
        assert_eq!(metrics_cache_count(&db, Some(day)).await, 1);
        assert_eq!(first[0]["daily"]["requests"]["total"], 3);

        delete_metric_audits(
            &db,
            &[
                "seed-deploy-day-1",
                "seed-deploy-day-2",
                "seed-deploy-day-3",
            ],
        )
        .await;
        let r = db
            .db
            .query("DELETE metrics WHERE date = $date")
            .bind(("date", day.format("%Y-%m-%d").to_string()))
            .await
            .expect("delete deploy metrics cache");
        r.check().expect("delete deploy metrics cache statement ok");

        let second = get_metrics_json(db.clone(), &token, day, day).await;
        assert_eq!(second.as_array().expect("second metrics").len(), 1);
        assert_eq!(second[0]["daily"]["requests"]["total"], 3);
        assert_eq!(
            metrics_summary_count(&db, "metrics_request_day", Some(day)).await,
            1
        );
    }

    /// GET /monitoring/metrics: today is returned dynamically but not cached.
    #[actix_web::test]
    async fn monitoring_metrics_today_is_not_cached() {
        let db = test_db().await.unwrap();
        let today = Utc::now().date_naive();
        seed_metric_audit(&db, "seed-today-dynamic", Some("u_today"), today, 200, 10).await;
        let (_, token) = make_admin(&db, "mon-metrics-today@test.local").await;

        let body = get_metrics_json(db.clone(), &token, today, today).await;
        assert_eq!(body.as_array().expect("metrics").len(), 1);
        assert_eq!(body[0]["date"], today.format("%Y-%m-%d").to_string());
        assert_eq!(body[0]["daily"]["requests"]["total"], 1);
        assert_eq!(metrics_cache_count(&db, Some(today)).await, 0);
    }
}

#[cfg(test)]
mod song_patch_http {
    use super::*;
    use actix_web::http::StatusCode;

    /// PATCH with only `not_a_song` (no `data`) is accepted; song data is unchanged.
    #[actix_web::test]
    async fn patch_song_not_a_song_only_without_data_is_200() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "patch-song-http@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();
        let song = create_song_with_title(&db, &user, "PatchOnlyTitle")
            .await
            .unwrap();
        assert!(!song.not_a_song);
        let orig_title = song.data.title().to_string();

        let app = test::init_service(build_app(db.clone())).await;
        let req = test::TestRequest::patch()
            .uri(&format!("/api/v1/songs/{}", song.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(r#"{"not_a_song":true}"#)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["not_a_song"], true);
        assert_eq!(
            body["data"]["titles"][0].as_str().unwrap(),
            orig_title.as_str()
        );
    }

    /// POST → GET → PATCH → GET preserves `data` fields (Phase 2 `SongData` contract).
    #[actix_web::test]
    async fn song_data_round_trips_through_post_get_patch_get() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "song-rt-phase2@test.local").await.unwrap();
        let collection_id = crate::test_helpers::ensure_test_collection(&db, &user)
            .await
            .unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;

        let create_json = format!(
            r#"{{
            "collection": "{collection_id}",
            "not_a_song": false,
            "blobs": [],
            "data": {{
                "titles": ["RoundTrip"],
                "subtitle": "sub",
                "sections": [],
                "tags": {{"hymn_type": "common"}}
            }}
        }}"#
        );

        let post = test::TestRequest::post()
            .uri("/api/v1/songs")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(create_json)
            .to_request();
        let resp = test::call_service(&app, post).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let created: serde_json::Value = test::read_body_json(resp).await;
        let id = created["id"].as_str().unwrap();

        let get1 = test::TestRequest::get()
            .uri(&format!("/api/v1/songs/{id}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, get1).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let g1: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(g1["data"]["titles"][0], "RoundTrip");
        assert_eq!(g1["data"]["subtitle"], "sub");
        assert_eq!(g1["data"]["tags"]["hymn_type"], "common");

        let patch = test::TestRequest::patch()
            .uri(&format!("/api/v1/songs/{id}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(r#"{"data":{"titles":["RoundTrip","Second"]}}"#)
            .to_request();
        let resp = test::call_service(&app, patch).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let get2 = test::TestRequest::get()
            .uri(&format!("/api/v1/songs/{id}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, get2).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let g2: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(g2["data"]["titles"][0], "RoundTrip");
        assert_eq!(g2["data"]["titles"][1], "Second");
        assert_eq!(g2["data"]["subtitle"], "sub");
        assert_eq!(g2["data"]["tags"]["hymn_type"], "common");
    }
}

#[cfg(test)]
mod song_acl_http {
    use super::*;
    use crate::resources::User;
    use crate::test_helpers::user_service;
    use actix_web::http::{StatusCode, header::LOCATION};
    use shared::user::Role;

    /// BLC-SONG-002: platform admin cannot **PUT** another user's song without library edit (**404**).
    #[actix_web::test]
    async fn blc_song_002_platform_admin_put_other_users_song_returns_404() {
        let db = test_db().await.unwrap();
        let owner = create_user(&db, "song-owner-pa@test.local").await.unwrap();
        let song = create_song_with_title(&db, &owner, "ProtectedTitle")
            .await
            .unwrap();

        let mut admin_raw = User::new("platform-admin-song@test.local");
        admin_raw.role = Role::Admin;
        let admin = user_service(&db).create_user(admin_raw).await.unwrap();
        let admin_token = create_session_token(&db, admin).await.unwrap();

        let app = test::init_service(build_app(db.clone())).await;
        let payload = r#"{
            "not_a_song": false,
            "blobs": [],
            "data": { "titles": ["Hacked"], "sections": [] }
        }"#;
        let req = test::TestRequest::put()
            .uri(&format!("/api/v1/songs/{}", song.id))
            .insert_header(("Authorization", format!("Bearer {admin_token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(payload)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    /// BLC-SONG-018: **PUT** with a previously unused id returns **201** and **`Location`**.
    #[actix_web::test]
    async fn blc_song_018_put_upsert_new_id_returns_201_with_location() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "song-upsert-http@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db)).await;
        let new_id = "http-upsert-new-song-id";
        let payload = r#"{
            "not_a_song": false,
            "blobs": [],
            "data": { "titles": ["Upsert Via PUT"], "sections": [] }
        }"#;
        let req = test::TestRequest::put()
            .uri(&format!("/api/v1/songs/{new_id}"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(payload)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let loc = resp.headers().get(LOCATION).unwrap().to_str().unwrap();
        assert!(loc.ends_with(&format!("/api/v1/songs/{new_id}")));
    }
}

#[cfg(test)]
mod blob_create_http {
    use super::*;
    use actix_web::http::StatusCode;

    /// BLC-BLOB-005: unsupported **`file_type`** on create returns **400**.
    #[actix_web::test]
    async fn blc_blob_005_unsupported_file_type_returns_400() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "blob-bad-ft@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db)).await;
        let req = test::TestRequest::post()
            .uri("/api/v1/blobs")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "application/json"))
            .set_payload(r#"{"file_type":"application/pdf","width":1,"height":1,"ocr":""}"#)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }
}

#[cfg(test)]
mod collection_cover_http {
    use super::*;
    use actix_web::http::StatusCode;

    #[actix_web::test]
    async fn put_collection_cover_route_returns_200() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "cover-route@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;

        let req = test::TestRequest::post()
            .uri("/api/v1/collections")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(serde_json::json!({
                "title": "Cover test",
                "cover": "",
                "songs": []
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let body: serde_json::Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        let col_id = body["id"].as_str().expect("collection id");

        let jpeg = crate::test_helpers::sample_cover_jpeg_bytes();

        let req = test::TestRequest::put()
            .uri(&format!("/api/v1/collections/{col_id}/cover"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "image/jpeg"))
            .set_payload(jpeg)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "PUT /collections/{{id}}/cover should be registered"
        );
        let body: serde_json::Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        let cover_id = body["cover"].as_str().expect("cover id");
        assert!(!cover_id.is_empty());

        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/blobs/{cover_id}/data"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = test::read_body(resp).await;
        assert!(
            bytes.len() > 100,
            "blob data should contain image bytes, got {}",
            bytes.len()
        );
    }
}

#[cfg(test)]
mod team_cover_http {
    use super::*;
    use actix_web::http::StatusCode;

    #[actix_web::test]
    async fn put_team_cover_route_returns_200() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "team-cover-route@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db.clone())).await;

        let req = test::TestRequest::post()
            .uri("/api/v1/teams")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(serde_json::json!({
                "name": "Cover test team",
                "members": []
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let body: serde_json::Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        let team_id = body["id"].as_str().expect("team id");

        let jpeg = crate::test_helpers::sample_cover_jpeg_bytes();

        let req = test::TestRequest::put()
            .uri(&format!("/api/v1/teams/{team_id}/cover"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("Content-Type", "image/jpeg"))
            .set_payload(jpeg)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "PUT /teams/{{id}}/cover should be registered"
        );
        let body: serde_json::Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        let cover_id = body["cover"].as_str().expect("cover id");
        assert!(!cover_id.is_empty());

        let req = test::TestRequest::get()
            .uri(&format!("/api/v1/blobs/{cover_id}/data"))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = test::read_body(resp).await;
        assert!(
            bytes.len() > 100,
            "blob data should contain image bytes, got {}",
            bytes.len()
        );
    }
}

mod media_http {
    use super::*;
    use actix_web::http::StatusCode;
    use shared::MoveOwner;
    use shared::error::Problem;
    use shared::media::{
        CreateMedia, CreateMediaContent, DuplicateMedia, Media, MediaContent, SpotifyResourceType,
        UpdateMedia,
    };

    #[actix_web::test]
    async fn media_url_crud_duplicate_move_pagination_and_problem_codes() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "media-http@test.local").await.unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db)).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateMedia {
                owner: None,
                title: "HTTP video".into(),
                content: CreateMediaContent::YouTube {
                    url: "https://youtu.be/dQw4w9WgXcQ?t=1".into(),
                },
                is_background: false,
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Media = test::read_body_json(response).await;
        assert!(matches!(created.content, MediaContent::YouTube { .. }));

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/media/{}", created.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();

        let request = test::TestRequest::put()
            .uri(&format!("/api/v1/media/{}", created.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("If-Match", etag))
            .set_json(UpdateMedia {
                title: "HTTP video updated".into(),
                content: Some(CreateMediaContent::YouTube {
                    url: "https://youtu.be/9bZkp7q19f0".into(),
                }),
                owner: None,
                is_background: None,
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::OK
        );

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/media/{}/duplicate", created.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(DuplicateMedia::default())
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let copy: Media = test::read_body_json(response).await;
        assert_ne!(copy.id, created.id);

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/media/{}/move", copy.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(MoveOwner {
                owner: copy.owner.clone(),
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::OK
        );

        let request = test::TestRequest::get()
            .uri("/api/v1/media?page=0&page_size=1&q=HTTP")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get("x-total-count").unwrap(), "2");
        let page: Vec<Media> = test::read_body_json(response).await;
        assert_eq!(page.len(), 1);

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/media/{}", copy.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let request = test::TestRequest::delete()
            .uri(&format!("/api/v1/media/{}", copy.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header(("If-Match", etag))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::NO_CONTENT
        );

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateMedia {
                owner: None,
                title: "Spotify playlist".into(),
                content: CreateMediaContent::Spotify {
                    url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=share".into(),
                },
                is_background: false,
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let spotify: Media = test::read_body_json(response).await;
        assert_eq!(
            spotify.content,
            MediaContent::Spotify {
                resource_type: SpotifyResourceType::Playlist,
                spotify_id: "37i9dQZF1DXcBWIGoYBM5M".into(),
                canonical_url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(),
            }
        );

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateMedia {
                owner: None,
                title: "Unsafe".into(),
                content: CreateMediaContent::YouTube {
                    url: "http://youtu.be/dQw4w9WgXcQ".into(),
                },
                is_background: false,
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let problem: Problem = test::read_body_json(response).await;
        assert_eq!(problem.code, "media_unsupported_url");

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateMedia {
                owner: None,
                title: "Unsupported Spotify URL".into(),
                content: CreateMediaContent::Spotify {
                    url: "https://open.spotify.com/album/4iV5W9uYEdYUVa79Axb7Rh".into(),
                },
                is_background: false,
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let problem: Problem = test::read_body_json(response).await;
        assert_eq!(problem.code, "media_invalid_url");
    }

    #[actix_web::test]
    async fn json_create_rejects_unsupported_tags_and_url_media_rejects_uploads() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "media-video-shell@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app(db)).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(serde_json::json!({
                "title": "Upload shell",
                "content": { "type": "video" }
            }))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        for content in [
            serde_json::json!({ "type": "livestream", "url": "https://example.com/live.m3u8" }),
            serde_json::json!({ "type": "web_page", "url": "https://example.com" }),
        ] {
            let request = test::TestRequest::post()
                .uri("/api/v1/media")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(serde_json::json!({
                    "title": "Removed URL type",
                    "content": content,
                }))
                .to_request();
            let response = test::call_service(&app, request).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateMedia {
                owner: None,
                title: "URL parent".into(),
                content: CreateMediaContent::YouTube {
                    url: "https://youtu.be/dQw4w9WgXcQ".into(),
                },
                is_background: false,
            })
            .to_request();
        let url_media: Media = test::read_body_json(test::call_service(&app, request).await).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(serde_json::json!({
                "target": { "type": "asset", "media_id": url_media.id, "kind": "video" },
                "sources": [{ "byte_length": 10, "content_type": "video/mp4" }],
            }))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let upload_session: serde_json::Value = test::read_body_json(response).await;
        let session_id = upload_session["id"].as_str().unwrap();
        let request = test::TestRequest::put()
            .uri(&format!(
                "/api/v1/media/upload-sessions/{session_id}/sources/0/chunks/0"
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_payload(b"fake-video".as_slice())
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::NO_CONTENT
        );
        let request = test::TestRequest::post()
            .uri(&format!(
                "/api/v1/media/upload-sessions/{session_id}/complete"
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

mod media_asset_http {
    use actix_web::http::StatusCode;
    use actix_web::http::header::{CONTENT_LENGTH, CONTENT_TYPE, RANGE};
    use actix_web::test;
    use shared::MediaAssetKind;
    use shared::media::{
        CreateMedia, CreateMediaContent, CreateUploadSession, CreateUploadedMedia, DuplicateMedia,
        MediaContent, UpdateMedia, UploadSession, UploadSessionTarget, UploadSourceDescriptor,
        UploadedMediaKind,
    };

    use crate::http_tests::{build_app_with_api_limits, create_session_token};
    use crate::settings::Settings;
    use crate::test_helpers::{
        TeamFixture, create_song_with_title, create_user, media_service, test_db,
    };

    fn media_test_settings() -> Settings {
        Settings {
            media_staging_dir: std::env::temp_dir()
                .join(format!(
                    "worshipviewer_http_tests_media_staging_{}",
                    uuid::Uuid::new_v4()
                ))
                .to_string_lossy()
                .into_owned(),
            media_final_dir: std::env::temp_dir()
                .join(format!(
                    "worshipviewer_http_tests_media_final_{}",
                    uuid::Uuid::new_v4()
                ))
                .to_string_lossy()
                .into_owned(),
            ..Settings::default()
        }
    }

    macro_rules! chunked_upload {
        ($app:expr, $token:expr, $target:expr, $sources:expr $(,)?) => {{
            let sources: Vec<(Vec<u8>, String)> = $sources;
            let request_body = CreateUploadSession {
                target: $target,
                sources: sources
                    .iter()
                    .map(|(bytes, content_type)| UploadSourceDescriptor {
                        byte_length: bytes.len() as u64,
                        content_type: Some(content_type.clone()),
                    })
                    .collect(),
            };
            let request = test::TestRequest::post()
                .uri("/api/v1/media/upload-sessions")
                .insert_header(("Authorization", format!("Bearer {}", $token)))
                .set_json(&request_body)
                .to_request();
            let response = test::call_service($app, request).await;
            assert_eq!(response.status(), StatusCode::CREATED);
            let session: UploadSession = test::read_body_json(response).await;
            for (source_index, (bytes, _)) in sources.iter().enumerate() {
                let chunk_size = session.chunk_size_bytes as usize;
                for (chunk_index, start) in (0..bytes.len()).step_by(chunk_size).enumerate() {
                    let end = (start + chunk_size).min(bytes.len());
                    let request = test::TestRequest::put()
                        .uri(&format!(
                            "/api/v1/media/upload-sessions/{}/sources/{source_index}/chunks/{chunk_index}",
                            session.id
                        ))
                        .insert_header(("Authorization", format!("Bearer {}", $token)))
                        .insert_header((CONTENT_TYPE, "application/octet-stream"))
                        .set_payload(bytes[start..end].to_vec())
                        .to_request();
                    let response = test::call_service($app, request).await;
                    assert_eq!(response.status(), StatusCode::NO_CONTENT);
                }
            }
            test::call_service(
                $app,
                test::TestRequest::post()
                    .uri(&format!(
                        "/api/v1/media/upload-sessions/{}/complete",
                        session.id
                    ))
                    .insert_header(("Authorization", format!("Bearer {}", $token)))
                    .to_request(),
            )
            .await
        }};
    }

    macro_rules! create_image {
        ($app:expr, $token:expr, $title:expr, $owner:expr, $is_background:expr $(,)?) => {{
            let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
            bytes.extend_from_slice(b" image data");
            let response = chunked_upload!(
                $app,
                $token,
                UploadSessionTarget::Create {
                    kind: UploadedMediaKind::Image,
                    metadata: CreateUploadedMedia {
                        title: $title.into(),
                        owner: Some($owner.into()),
                        is_background: $is_background,
                    },
                },
                vec![(bytes, "image/png".into())],
            );
            assert_eq!(response.status(), StatusCode::CREATED);
            test::read_body_json(response).await
        }};
    }

    async fn writer_media(
        db: &std::sync::Arc<crate::database::Database>,
        fixture: &TeamFixture,
    ) -> shared::media::Media {
        media_service(db)
            .create_for_user(
                &crate::test_helpers::auth_ctx_for_user(db, &fixture.writer)
                    .await
                    .unwrap(),
                CreateMedia {
                    owner: Some(fixture.shared_team_id.clone()),
                    title: "Asset parent".into(),
                    content: CreateMediaContent::YouTube {
                        url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
                    },
                    is_background: false,
                },
            )
            .await
            .unwrap()
    }

    #[actix_web::test]
    async fn mixed_deck_commit_preserves_uploaded_assets() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(b"image data");
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::SlideDeck,
                metadata: CreateUploadedMedia {
                    title: "Mixed".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: false
                },
            },
            vec![(png, "image/png".into())]
        );
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!("/api/v1/media/{}/deck/revisions", media.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        let draft: shared::media::Media = test::read_body_json(response).await;
        let pending = draft.pending_revision.unwrap();
        let blob_id = pending.pages[0].blob_id.clone();
        let request = serde_json::json!({"revision_id":pending.revision_id, "pages":[{"markdown":"# Intro"},{"page_id":pending.pages[0].id},{"markdown":"End"}]});
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!("/api/v1/media/{}/deck/commit", media.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(request)
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let saved: shared::media::Media = test::read_body_json(response).await;
        match saved.content {
            shared::media::MediaContent::SlideDeck { pages } => {
                assert_eq!(pages.len(), 3);
                assert_eq!(pages[1].blob_id, blob_id);
                assert_eq!(pages[2].markdown.as_deref(), Some("End"));
            }
            other => panic!("unexpected content {other:?}"),
        }
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!(
                    "/api/v1/media/{}/assets/{}/data",
                    media.id, blob_id
                ))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[actix_web::test]
    async fn markdown_deck_can_be_created_edited_and_duplicated() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;
        let response = test::call_service(&app, test::TestRequest::post().uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(serde_json::json!({"title":"Markdown", "owner":fixture.shared_team_id, "content":{"type":"slide_deck"}})).to_request()).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!("/api/v1/media/{}/deck/revisions", media.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let draft: shared::media::Media = test::read_body_json(response).await;
        let pending = draft.pending_revision.unwrap();
        let revision = pending.revision_id;
        let legacy = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!("/api/v1/media/{}/deck/commit", media.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(
                    serde_json::json!({"revision_id":revision, "page_ids":[pending.pages[0].id]}),
                )
                .to_request(),
        )
        .await;
        assert_eq!(legacy.status(), StatusCode::BAD_REQUEST);
        let response = test::call_service(&app, test::TestRequest::post().uri(&format!("/api/v1/media/{}/deck/commit", media.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(serde_json::json!({"revision_id":revision, "pages":[{"markdown":"# Welcome", "section_title":"Intro"},{"markdown":"**Next**"}]})).to_request()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let saved: shared::media::Media = test::read_body_json(response).await;
        match saved.content {
            shared::media::MediaContent::SlideDeck { pages } => {
                assert_eq!(pages.len(), 2);
                assert_eq!(pages[0].markdown.as_deref(), Some("# Welcome"));
                assert_eq!(pages[0].section_title.as_deref(), Some("Intro"));
            }
            other => panic!("unexpected content: {other:?}"),
        }
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!("/api/v1/media/{}/duplicate", media.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(serde_json::json!({}))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let copied: shared::media::Media = test::read_body_json(response).await;
        match copied.content {
            shared::media::MediaContent::SlideDeck { pages } => {
                assert_eq!(pages[0].markdown.as_deref(), Some("# Welcome"))
            }
            other => panic!("unexpected content: {other:?}"),
        }
    }

    #[actix_web::test]
    async fn chunked_deck_creation_is_synchronous_and_deliverable() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let settings = media_test_settings();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(settings.clone()),
        ))
        .await;
        let mut image = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        image.extend_from_slice(b"image data");
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::SlideDeck,
                metadata: CreateUploadedMedia {
                    title: "Deck".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: false,
                },
            },
            vec![(image, "image/png".into())],
        );
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        let asset_id = match &media.content {
            shared::media::MediaContent::SlideDeck { pages } => pages[0].blob_id.clone(),
            other => panic!("expected deck, got {other:?}"),
        };

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, asset_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .insert_header((RANGE, "bytes=0-3"))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            &test::read_body(response).await[..],
            &[0x89, b'P', b'N', b'G']
        );

        let request = test::TestRequest::default()
            .method(actix_web::http::Method::HEAD)
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, asset_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::OK
        );
    }

    #[actix_web::test]
    async fn image_background_upload_filter_pagination_and_asset_acl() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let writer_token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let guest_token = create_session_token(&db, fixture.guest.clone())
            .await
            .unwrap();
        let outsider_token = create_session_token(&db, fixture.non_member.clone())
            .await
            .unwrap();
        let settings = media_test_settings();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(settings),
        ))
        .await;

        let first: shared::media::Media = create_image!(
            &app,
            &writer_token,
            "Background one",
            &fixture.shared_team_id,
            true,
        );
        let regular: shared::media::Media = create_image!(
            &app,
            &writer_token,
            "Ordinary image",
            &fixture.shared_team_id,
            false,
        );
        let second: shared::media::Media = create_image!(
            &app,
            &writer_token,
            "Background two",
            &fixture.shared_team_id,
            true,
        );
        assert!(first.is_background);
        assert!(!regular.is_background);
        assert!(second.is_background);
        let first_asset = match &first.content {
            MediaContent::Image { blob_id } => blob_id,
            other => panic!("expected image, got {other:?}"),
        };

        let request = test::TestRequest::get()
            .uri("/api/v1/media?is_background=true&page=0&page_size=1")
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get("x-total-count").unwrap(), "2");
        let link = response.headers().get("link").unwrap().to_str().unwrap();
        assert!(link.contains("is_background=true"));
        assert!(link.contains("page=1"));
        let page_zero: Vec<shared::media::Media> = test::read_body_json(response).await;
        assert_eq!(page_zero.len(), 1);
        assert!(page_zero[0].is_background);

        let request = test::TestRequest::get()
            .uri("/api/v1/media?is_background=true&page=1&page_size=1")
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.headers().get("x-total-count").unwrap(), "2");
        let page_one: Vec<shared::media::Media> = test::read_body_json(response).await;
        assert_eq!(page_one.len(), 1);
        assert!(page_one[0].is_background);
        assert_ne!(page_zero[0].id, page_one[0].id);

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{first_asset}/data",
                first.id
            ))
            .insert_header(("Authorization", format!("Bearer {guest_token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            test::read_body(response)
                .await
                .starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])
        );

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/media/{}/duplicate", first.id))
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .set_json(DuplicateMedia::default())
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let duplicate: shared::media::Media = test::read_body_json(response).await;
        assert!(duplicate.is_background);
        assert_ne!(duplicate.id, first.id);
        let duplicate_asset = match duplicate.content {
            MediaContent::Image { blob_id } => blob_id,
            other => panic!("expected duplicate image, got {other:?}"),
        };
        assert_ne!(duplicate_asset, *first_asset);
        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{first_asset}/data",
                first.id
            ))
            .insert_header(("Authorization", format!("Bearer {outsider_token}")))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::NOT_FOUND
        );

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/media/{}", first.id))
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let request = test::TestRequest::put()
            .uri(&format!("/api/v1/media/{}", first.id))
            .insert_header(("Authorization", format!("Bearer {writer_token}")))
            .insert_header(("If-Match", etag))
            .set_json(UpdateMedia {
                title: first.title.clone(),
                content: None,
                owner: None,
                is_background: Some(false),
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let updated: shared::media::Media = test::read_body_json(response).await;
        assert!(!updated.is_background);
    }

    #[actix_web::test]
    async fn background_flag_is_rejected_for_url_media_and_invalid_image_bytes() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db,
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;
        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateMedia {
                owner: Some(fixture.shared_team_id.clone()),
                title: "Not an image".into(),
                content: CreateMediaContent::YouTube {
                    url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
                },
                is_background: true,
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::BAD_REQUEST
        );

        let request = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::Image,
                metadata: CreateUploadedMedia {
                    title: "Invalid image".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: true,
                },
            },
            vec![(b"not an image".to_vec(), "image/png".into())],
        );
        assert_eq!(request.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn failed_chunked_deck_creation_leaves_no_media_or_assets() {
        use serde::Deserialize;
        use surrealdb::types::SurrealValue;

        #[derive(Deserialize, SurrealValue)]
        struct CountRow {
            count: i64,
        }

        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let settings = media_test_settings();
        let final_dir = settings.media_final_dir.clone();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(settings),
        ))
        .await;
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(b"image data");
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::SlideDeck,
                metadata: CreateUploadedMedia {
                    title: "Broken deck".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: false,
                },
            },
            vec![
                (png, "image/png".into()),
                (b"%PDF-not-a-document".to_vec(), "application/pdf".into()),
            ],
        );
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        for _ in 0..20 {
            let mut response = db
                .db
                .query("SELECT count() AS count FROM media_asset GROUP ALL")
                .await
                .unwrap();
            let count = response
                .take::<Vec<CountRow>>(0)
                .unwrap()
                .first()
                .map_or(0, |row| row.count);
            if count == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        let media: Vec<shared::media::Media> = test::call_and_read_body_json(
            &app,
            test::TestRequest::get()
                .uri("/api/v1/media?page=0&page_size=50")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert!(media.is_empty());
        let final_files = std::fs::read_dir(final_dir)
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(final_files, 0);
    }

    #[actix_web::test]
    async fn upload_rejects_oversize_with_content_length() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;
        let media = writer_media(&db, &fixture).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateUploadSession {
                target: UploadSessionTarget::Asset {
                    media_id: media.id,
                    kind: MediaAssetKind::Image,
                    replace_page: None,
                    role: None,
                },
                sources: vec![UploadSourceDescriptor {
                    byte_length: 999_999_999,
                    content_type: Some("image/png".into()),
                }],
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    #[cfg(target_os = "linux")]
    #[actix_web::test]
    async fn upload_session_completes_when_staging_is_on_another_filesystem() {
        use std::os::unix::fs::MetadataExt;

        let staging_root = std::path::Path::new("/dev/shm");
        if !staging_root.is_dir()
            || std::fs::metadata(staging_root).unwrap().dev()
                == std::fs::metadata(std::env::temp_dir()).unwrap().dev()
        {
            eprintln!("Skipping cross-filesystem upload test: no separate /dev/shm filesystem");
            return;
        }

        let storage_dir = tempfile::Builder::new()
            .prefix("worshipviewer_media_cross_device_")
            .tempdir_in(staging_root)
            .unwrap();
        let settings = Settings {
            media_staging_dir: storage_dir
                .path()
                .join("staging")
                .to_string_lossy()
                .into_owned(),
            media_final_dir: storage_dir
                .path()
                .join("final")
                .to_string_lossy()
                .into_owned(),
            ..Settings::default()
        };
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(db, 50, 200, Some(settings))).await;

        let audio = b"cross-filesystem audio";
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::Audio,
                metadata: CreateUploadedMedia {
                    title: "Cross-filesystem audio".into(),
                    owner: Some(fixture.shared_team_id),
                    is_background: false,
                },
            },
            vec![(audio.to_vec(), "audio/mpeg".into())],
        );
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        let asset_id = match media.content {
            MediaContent::Audio { blob_id, .. } => blob_id,
            other => panic!("expected audio, got {other:?}"),
        };

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!(
                    "/api/v1/media/{}/assets/{}/data",
                    media.id, asset_id
                ))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(&test::read_body(response).await[..], audio);
    }

    #[actix_web::test]
    async fn upload_session_accepts_source_larger_than_http1_request_limit_without_partial_asset() {
        use serde::Deserialize;
        use surrealdb::types::SurrealValue;

        #[derive(Deserialize, SurrealValue)]
        struct CountRow {
            count: i64,
        }

        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let settings = media_test_settings();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(settings),
        ))
        .await;
        let total_bytes = 33 * 1024 * 1024;
        let bytes = vec![0xA5; total_bytes];
        let request = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateUploadSession {
                target: UploadSessionTarget::Create {
                    kind: UploadedMediaKind::Video,
                    metadata: CreateUploadedMedia {
                        title: "Large chunked video".into(),
                        owner: Some(fixture.shared_team_id.clone()),
                        is_background: false,
                    },
                },
                sources: vec![UploadSourceDescriptor {
                    byte_length: total_bytes as u64,
                    content_type: Some("video/mp4".into()),
                }],
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let session: UploadSession = test::read_body_json(response).await;

        let mut result = db
            .db
            .query("SELECT count() AS count FROM media_asset GROUP ALL")
            .await
            .unwrap();
        let count = result.take::<Vec<CountRow>>(0).unwrap()[0].count;
        assert_eq!(count, 0, "chunks must not create visible asset records");
        let media: Vec<shared::media::Media> = test::call_and_read_body_json(
            &app,
            test::TestRequest::get()
                .uri("/api/v1/media?page=0&page_size=50")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert!(media.is_empty(), "Media is created only after completion");

        let chunk_size = session.chunk_size_bytes as usize;
        for (chunk_index, start) in (0..total_bytes).step_by(chunk_size).enumerate() {
            let end = (start + chunk_size).min(total_bytes);
            let request = test::TestRequest::put()
                .uri(&format!(
                    "/api/v1/media/upload-sessions/{}/sources/0/chunks/{chunk_index}",
                    session.id
                ))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .insert_header((CONTENT_TYPE, "application/octet-stream"))
                .set_payload(bytes[start..end].to_vec())
                .to_request();
            assert_eq!(
                test::call_service(&app, request).await.status(),
                StatusCode::NO_CONTENT
            );
        }

        let request = test::TestRequest::post()
            .uri(&format!(
                "/api/v1/media/upload-sessions/{}/complete",
                session.id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        let asset_id = match media.content {
            MediaContent::Video { blob_id, .. } => blob_id,
            other => panic!("expected video, got {other:?}"),
        };
        let request = test::TestRequest::default()
            .method(actix_web::http::Method::HEAD)
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, asset_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(CONTENT_LENGTH).unwrap(),
            total_bytes.to_string().as_str()
        );
    }

    #[actix_web::test]
    async fn incomplete_upload_session_rejects_out_of_order_chunks_and_can_be_aborted() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let settings = media_test_settings();
        let staging_dir = settings.media_staging_dir.clone();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(settings),
        ))
        .await;
        let media = writer_media(&db, &fixture).await;
        let request = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateUploadSession {
                target: UploadSessionTarget::Asset {
                    media_id: media.id,
                    kind: MediaAssetKind::Audio,
                    replace_page: None,
                    role: None,
                },
                sources: vec![UploadSourceDescriptor {
                    byte_length: 4,
                    content_type: Some("audio/ogg".into()),
                }],
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let session: UploadSession = test::read_body_json(response).await;

        let request = test::TestRequest::put()
            .uri(&format!(
                "/api/v1/media/upload-sessions/{}/sources/0/chunks/1",
                session.id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_payload(b"data".as_slice())
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::BAD_REQUEST
        );

        let request = test::TestRequest::post()
            .uri(&format!(
                "/api/v1/media/upload-sessions/{}/complete",
                session.id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::BAD_REQUEST
        );

        let request = test::TestRequest::delete()
            .uri(&format!("/api/v1/media/upload-sessions/{}", session.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(std::fs::read_dir(staging_dir).unwrap().count(), 0);
    }

    #[actix_web::test]
    async fn guest_cannot_upload_assets() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let guest_token = create_session_token(&db, fixture.guest.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;
        let media = writer_media(&db, &fixture).await;

        let guest_upload = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {guest_token}")))
            .set_json(CreateUploadSession {
                target: UploadSessionTarget::Asset {
                    media_id: media.id,
                    kind: MediaAssetKind::Audio,
                    replace_page: None,
                    role: None,
                },
                sources: vec![UploadSourceDescriptor {
                    byte_length: 1,
                    content_type: Some("audio/ogg".into()),
                }],
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, guest_upload).await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[actix_web::test]
    async fn audio_and_video_uploads_preserve_original_bytes() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let settings = media_test_settings();
        let app = test::init_service(build_app_with_api_limits(
            db.clone(),
            50,
            200,
            Some(settings),
        ))
        .await;
        let original = b"raw-webm-video";
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::Video,
                metadata: CreateUploadedMedia {
                    title: "Raw video".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: false,
                },
            },
            vec![(original.to_vec(), "video/webm".into())],
        );
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        let original_asset_id = match &media.content {
            MediaContent::Video {
                blob_id,
                duration_ms,
                width,
                height,
                ..
            } => {
                assert_eq!((*duration_ms, *width, *height), (0, 0, 0));
                blob_id.clone()
            }
            other => panic!("expected video, got {other:?}"),
        };

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, original_asset_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get(CONTENT_TYPE).unwrap(), "video/webm");
        assert_eq!(
            response.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
        assert_eq!(&test::read_body(response).await[..], original);

        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Asset {
                media_id: media.id.clone(),
                kind: MediaAssetKind::Video,
                replace_page: None,
                role: None,
            },
            vec![(
                b"<script>location='/api/v1/users'</script>".to_vec(),
                "text/html".into(),
            )],
        );
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let replacement = b"raw-quicktime-video";
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Asset {
                media_id: media.id.clone(),
                kind: MediaAssetKind::Video,
                replace_page: None,
                role: None,
            },
            vec![(replacement.to_vec(), "video/quicktime".into())],
        );
        assert_eq!(response.status(), StatusCode::OK);
        let replaced: shared::media::Media = test::read_body_json(response).await;
        let replacement_asset_id = match replaced.content {
            MediaContent::Video { blob_id, .. } => blob_id,
            other => panic!("expected video, got {other:?}"),
        };
        assert_ne!(replacement_asset_id, original_asset_id);

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, replacement_asset_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(CONTENT_TYPE).unwrap(),
            "video/quicktime"
        );
        assert_eq!(&test::read_body(response).await[..], replacement);

        let audio = b"raw-ogg-audio";
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::Audio,
                metadata: CreateUploadedMedia {
                    title: "Raw audio".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: false,
                },
            },
            vec![(audio.to_vec(), "audio/ogg".into())],
        );
        assert_eq!(response.status(), StatusCode::CREATED);
        let audio_media: shared::media::Media = test::read_body_json(response).await;
        let audio_asset_id = match audio_media.content {
            MediaContent::Audio {
                blob_id,
                duration_ms,
            } => {
                assert_eq!(duration_ms, 0);
                blob_id
            }
            other => panic!("expected audio, got {other:?}"),
        };
        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                audio_media.id, audio_asset_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get(CONTENT_TYPE).unwrap(), "audio/ogg");
        assert_eq!(&test::read_body(response).await[..], audio);
    }

    #[actix_web::test]
    async fn video_thumbnail_upload_replaces_and_delivers_image_asset() {
        let db = test_db().await.unwrap();
        let fixture = TeamFixture::build(&db).await.unwrap();
        let token = create_session_token(&db, fixture.writer.clone())
            .await
            .unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db,
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;

        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Create {
                kind: UploadedMediaKind::Video,
                metadata: CreateUploadedMedia {
                    title: "Video with thumbnail".into(),
                    owner: Some(fixture.shared_team_id.clone()),
                    is_background: false,
                },
            },
            vec![(b"raw-webm-video".to_vec(), "video/webm".into())],
        );
        assert_eq!(response.status(), StatusCode::CREATED);
        let media: shared::media::Media = test::read_body_json(response).await;
        assert!(matches!(media.content, MediaContent::Video { .. }));

        let first_thumbnail = b"\x89PNG\r\n\x1a\nfirst";
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Asset {
                media_id: media.id.clone(),
                kind: MediaAssetKind::Image,
                replace_page: None,
                role: Some("thumbnail".into()),
            },
            vec![(first_thumbnail.to_vec(), "image/png".into())],
        );
        assert_eq!(response.status(), StatusCode::OK);
        let media: shared::media::Media = test::read_body_json(response).await;
        let first_thumbnail_id = match &media.content {
            MediaContent::Video {
                thumbnail_blob_id: Some(id),
                ..
            } => id.clone(),
            other => panic!("expected video thumbnail, got {other:?}"),
        };

        let second_thumbnail = b"\x89PNG\r\n\x1a\nsecond";
        let response = chunked_upload!(
            &app,
            token,
            UploadSessionTarget::Asset {
                media_id: media.id.clone(),
                kind: MediaAssetKind::Image,
                replace_page: None,
                role: Some("thumbnail".into()),
            },
            vec![(second_thumbnail.to_vec(), "image/png".into())],
        );
        assert_eq!(response.status(), StatusCode::OK);
        let media: shared::media::Media = test::read_body_json(response).await;
        let second_thumbnail_id = match &media.content {
            MediaContent::Video {
                thumbnail_blob_id: Some(id),
                ..
            } => id.clone(),
            other => panic!("expected video thumbnail, got {other:?}"),
        };
        assert_ne!(second_thumbnail_id, first_thumbnail_id);

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, first_thumbnail_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::NOT_FOUND
        );

        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                media.id, second_thumbnail_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get(CONTENT_TYPE).unwrap(), "image/png");
        assert_eq!(&test::read_body(response).await[..], second_thumbnail);

        let request = test::TestRequest::post()
            .uri(&format!("/api/v1/media/{}/duplicate", media.id))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(DuplicateMedia::default())
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let duplicate: shared::media::Media = test::read_body_json(response).await;
        let duplicate_thumbnail_id = match duplicate.content {
            MediaContent::Video {
                thumbnail_blob_id: Some(id),
                ..
            } => id,
            other => panic!("expected duplicated video thumbnail, got {other:?}"),
        };
        assert_ne!(duplicate_thumbnail_id, second_thumbnail_id);
        let request = test::TestRequest::get()
            .uri(&format!(
                "/api/v1/media/{}/assets/{}/data",
                duplicate.id, duplicate_thumbnail_id
            ))
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers().get(CONTENT_TYPE).unwrap(), "image/png");
        assert_eq!(&test::read_body(response).await[..], second_thumbnail);

        let request = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateUploadSession {
                target: UploadSessionTarget::Asset {
                    media_id: media.id.clone(),
                    kind: MediaAssetKind::Video,
                    replace_page: None,
                    role: Some("thumbnail".into()),
                },
                sources: vec![UploadSourceDescriptor {
                    byte_length: 13,
                    content_type: Some("video/webm".into()),
                }],
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::BAD_REQUEST
        );

        let request = test::TestRequest::post()
            .uri("/api/v1/media/upload-sessions")
            .insert_header(("Authorization", format!("Bearer {token}")))
            .set_json(CreateUploadSession {
                target: UploadSessionTarget::Asset {
                    media_id: media.id.clone(),
                    kind: MediaAssetKind::Image,
                    replace_page: None,
                    role: Some("poster".into()),
                },
                sources: vec![UploadSourceDescriptor {
                    byte_length: second_thumbnail.len() as u64,
                    content_type: Some("image/png".into()),
                }],
            })
            .to_request();
        assert_eq!(
            test::call_service(&app, request).await.status(),
            StatusCode::BAD_REQUEST
        );
    }

    /// BLC-SONG-023: tracks allow signed offsets, upload one-to-one, and expose range playback.
    #[actix_web::test]
    async fn song_track_upload_patch_stream_and_delete() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "song-track-http@test.local")
            .await
            .unwrap();
        let song = create_song_with_title(&db, &user, "Track hymn")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let app = test::init_service(build_app_with_api_limits(
            db,
            50,
            200,
            Some(media_test_settings()),
        ))
        .await;

        let mut mp3 = vec![0xff, 0xfb, 0x90, 0xc4];
        mp3.resize(417, 0);
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/api/v1/media/upload-sessions")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(CreateUploadSession {
                    target: UploadSessionTarget::SongTrack {
                        song_id: song.id.clone(),
                        offset_samples: -1234,
                        first_section_offset_beats: 0,
                    },
                    sources: vec![UploadSourceDescriptor {
                        byte_length: mp3.len() as u64,
                        content_type: Some("audio/mpeg".into()),
                    }],
                })
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let session: UploadSession = test::read_body_json(response).await;
        let response = test::call_service(
            &app,
            test::TestRequest::put()
                .uri(&format!(
                    "/api/v1/media/upload-sessions/{}/sources/0/chunks/0",
                    session.id
                ))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .insert_header((CONTENT_TYPE, "application/octet-stream"))
                .set_payload(mp3)
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!(
                    "/api/v1/media/upload-sessions/{}/complete",
                    session.id
                ))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let uploaded: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(uploaded["format"], "mp3");
        assert_eq!(uploaded["offset_samples"], -1234);
        assert_eq!(uploaded["sample_rate_hz"], 44_100);

        let response = test::call_service(
            &app,
            test::TestRequest::patch()
                .uri(&format!("/api/v1/songs/{}/track", song.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(serde_json::json!({ "offset_samples": -9999 }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let patched: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(patched["offset_samples"], -9999);

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/songs/{}/track/data", song.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .insert_header((RANGE, "bytes=0-3"))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers().get(CONTENT_TYPE).unwrap(), "audio/mpeg");
        assert_eq!(
            &test::read_body(response).await[..],
            &[0xff, 0xfb, 0x90, 0xc4]
        );

        let response = test::call_service(
            &app,
            test::TestRequest::delete()
                .uri(&format!("/api/v1/songs/{}/track", song.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/songs/{}/track", song.id))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

mod spa_fallback_guard {
    use actix_web::http::StatusCode;
    use actix_web::{App, ResponseError, test};

    use crate::error::AppError;
    use crate::frontend;

    #[actix_web::test]
    async fn oauth_consent_serves_spa_without_shadowing_oauth_endpoints() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>spa</html>").unwrap();
        let static_path = dir.path().to_string_lossy().into_owned();
        let app = test::init_service(
            App::new()
                .configure(|cfg| crate::mcp::configure_oauth(cfg, 1000, 1000, 1000, 1000))
                .service(frontend::rest::scope(&static_path)),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/oauth/consent?request_id=example")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(String::from_utf8_lossy(&test::read_body(resp).await).contains("<html>spa</html>"));

        let req = test::TestRequest::get()
            .uri("/oauth/authorize")
            .peer_addr("127.0.0.1:12345".parse().unwrap())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let req = test::TestRequest::get()
            .uri("/oauth/unknown")
            .peer_addr("127.0.0.1:12345".parse().unwrap())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn unknown_path_under_api_or_auth_returns_problem_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>spa</html>").unwrap();
        let static_path = dir.path().to_string_lossy().into_owned();
        let app = test::init_service(App::new().service(frontend::rest::scope(&static_path))).await;

        for uri in [
            "/api/v1/definitely/not/a/route",
            "/api/v2/foo",
            "/auth/not-a-real-endpoint",
        ] {
            let req = test::TestRequest::get().uri(uri).to_request();
            let resp = test::call_service(&app, req).await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "uri={uri}");
            let ct = resp
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .unwrap_or("");
            assert!(
                ct.contains("application/problem+json"),
                "expected problem+json, got {ct} for {uri}"
            );
            let body = test::read_body(resp).await;
            let s = String::from_utf8_lossy(&body);
            assert!(
                !s.contains("<html"),
                "should not return SPA shell for {uri}"
            );
        }
    }

    #[actix_web::test]
    async fn spa_route_still_serves_index_html() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>spa</html>").unwrap();
        let static_path = dir.path().to_string_lossy().into_owned();
        let app = test::init_service(App::new().service(frontend::rest::scope(&static_path))).await;

        let req = test::TestRequest::get().uri("/app/deep/link").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            resp.headers().get("content-security-policy").is_none(),
            "non-output SPA routes must not receive the AV output CSP"
        );
        let body = test::read_body(resp).await;
        assert!(String::from_utf8_lossy(&body).contains("spa"));
    }

    #[actix_web::test]
    async fn player_output_html_gets_route_scoped_csp() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>spa</html>").unwrap();
        let static_path = dir.path().to_string_lossy().into_owned();
        let app = test::init_service(App::new().service(frontend::rest::scope(&static_path))).await;

        let req = test::TestRequest::get()
            .uri("/player/output?s=shared")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let csp = resp
            .headers()
            .get("content-security-policy")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        assert_eq!(csp, frontend::rest::AV_OUTPUT_CSP);
        assert!(csp.contains("https://www.youtube.com"));
        assert!(csp.contains("frame-src"));
        assert!(csp.contains("https:"));
    }

    #[actix_web::test]
    async fn api_not_found_does_not_receive_output_csp() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html/>").unwrap();
        let static_path = dir.path().to_string_lossy().into_owned();
        let app = test::init_service(App::new().service(frontend::rest::scope(&static_path))).await;
        let req = test::TestRequest::get().uri("/api/missing").to_request();
        let resp = test::call_service(&app, req).await;
        assert!(resp.headers().get("content-security-policy").is_none());
    }

    #[actix_web::test]
    async fn not_found_body_is_problem_details_shape() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html/>").unwrap();
        let static_path = dir.path().to_string_lossy().into_owned();
        let app = test::init_service(App::new().service(frontend::rest::scope(&static_path))).await;
        let req = test::TestRequest::get().uri("/api/missing").to_request();
        let resp = test::call_service(&app, req).await;
        let expected = AppError::NotFound("not found".into()).error_response();
        assert_eq!(resp.status(), expected.status());
    }
}

#[cfg(test)]
mod setlist_items_http {
    use super::*;
    use actix_web::http::StatusCode;
    use chordlib::types::SimpleChord;
    use shared::media::{CreateMedia, CreateMediaContent, Media};
    use shared::player::{
        AvFontFamily, AvGeometryOverlay, AvHorizontalAlign, AvTextAlign, AvTextShadow,
        AvTextTransform, AvVerticalAlign, Player, PlayerBackground, PlayerBackgroundImage,
        PlayerBackgroundVideo, PlayerContentLayer, PlayerForegroundSettings,
    };
    use shared::setlist::{CreateSetlist, Setlist, SetlistItem, SongLink};
    use shared::song::Song;

    use crate::test_helpers::create_song_with_title;

    fn foreground_settings() -> PlayerForegroundSettings {
        PlayerForegroundSettings {
            content_layer: PlayerContentLayer {
                max_lines_per_slide: 3,
                balance_slide_lines: false,
                font_size: 72,
                font_family: AvFontFamily::Arial,
                text_align: AvTextAlign::Left,
                vertical_align: AvVerticalAlign::Bottom,
                horizontal_align: AvHorizontalAlign::Right,
                text_shadow: AvTextShadow::Medium,
                text_transform: AvTextTransform::Capitalize,
                primary_text_lightness: 92,
                secondary_text_lightness: 58,
            },
            bilingual_enabled: true,
        }
    }

    #[actix_web::test]
    async fn mixed_items_roundtrip_player_views_stale_links_and_old_field_rejection() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "setlist-items@test.local").await.unwrap();
        let token = create_session_token(&db, user.clone()).await.unwrap();
        let song_a = create_song_with_title(&db, &user, "Alpha").await.unwrap();
        let song_b = create_song_with_title(&db, &user, "Beta").await.unwrap();
        let app = test::init_service(build_app(db)).await;
        let auth = format!("Bearer {token}");

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", auth.clone()))
            .set_json(CreateMedia {
                owner: None,
                title: "Ready video".into(),
                content: CreateMediaContent::YouTube {
                    url: "https://youtu.be/dQw4w9WgXcQ".into(),
                },
                is_background: false,
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let ready: Media = test::read_body_json(response).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/media")
            .insert_header(("Authorization", auth.clone()))
            .set_json(CreateMedia {
                owner: None,
                title: "Second video".into(),
                content: CreateMediaContent::YouTube {
                    url: "https://youtu.be/9bZkp7q19f0".into(),
                },
                is_background: false,
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let second: Media = test::read_body_json(response).await;

        let request = test::TestRequest::post()
            .uri("/api/v1/setlists")
            .insert_header(("Authorization", auth.clone()))
            .set_json(serde_json::json!({
                "title": "Legacy songs field",
                "songs": [{ "id": song_a.id }]
            }))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let items = vec![
            SetlistItem::media(&ready.id),
            SetlistItem::Song(SongLink {
                id: song_a.id.clone(),
                nr: Some("1".into()),
                key: None,
                capo_shape: Some(SimpleChord::new(10)),
                tempo: Some(88),
                language: Some("de".into()),
                flow: None,
                background: Some(Box::new(PlayerBackground {
                    preset: 2,
                    image: Some(PlayerBackgroundImage {
                        media_id: "missing-background-media".into(),
                        asset_id: "missing-background-asset".into(),
                    }),
                    video: None,
                    geometry_overlay: Some(AvGeometryOverlay::Circle),
                    geometry_overlay_rotated_background: Some(false),
                    geometry_overlay_opacity: Some(82),
                    geometry_overlay_color: Some(64),
                    geometry_overlay_size: Some(73),
                    geometry_overlay_thickness: Some(71),
                })),
                foreground: Some(Box::new(foreground_settings())),
            }),
            SetlistItem::media(&second.id),
            SetlistItem::Song(SongLink {
                id: song_a.id.clone(),
                nr: Some("2".into()),
                key: None,
                capo_shape: None,
                tempo: None,
                language: None,
                flow: None,
                background: None,
                foreground: None,
            }),
            SetlistItem::media(&ready.id),
            SetlistItem::Song(SongLink {
                id: song_b.id.clone(),
                nr: None,
                key: None,
                capo_shape: None,
                tempo: None,
                language: None,
                flow: None,
                background: Some(Box::new(PlayerBackground {
                    preset: 2,
                    image: None,
                    video: Some(PlayerBackgroundVideo {
                        media_id: "missing-video-media".into(),
                        asset_id: "missing-video-asset".into(),
                        thumbnail_asset_id: Some("missing-video-thumb".into()),
                    }),
                    geometry_overlay: None,
                    geometry_overlay_rotated_background: None,
                    geometry_overlay_opacity: None,
                    geometry_overlay_color: None,
                    geometry_overlay_size: None,
                    geometry_overlay_thickness: None,
                })),
                foreground: None,
            }),
        ];
        let request = test::TestRequest::post()
            .uri("/api/v1/setlists")
            .insert_header(("Authorization", auth.clone()))
            .set_json(CreateSetlist {
                owner: None,
                title: "Mixed service".into(),
                items: items.clone(),
            })
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Setlist = test::read_body_json(response).await;
        assert_eq!(created.items, items);

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let setlist_etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let fetched: Setlist = test::read_body_json(response).await;
        assert_eq!(fetched.items, items);
        assert_eq!(fetched.items[1].as_song().unwrap().tempo, Some(88));
        assert_eq!(
            fetched.items[1].as_song().unwrap().background,
            items[1].as_song().unwrap().background
        );
        assert_eq!(
            fetched.items[1].as_song().unwrap().foreground,
            items[1].as_song().unwrap().foreground
        );
        assert_eq!(
            fetched.items[1].as_song().unwrap().language.as_deref(),
            Some("de")
        );

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}/songs", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let songs: Vec<Song> = test::read_body_json(response).await;
        assert_eq!(songs.len(), 3);
        assert_eq!(songs[0].id, song_a.id);
        assert_eq!(songs[1].id, song_a.id);
        assert_eq!(songs[2].id, song_b.id);

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}/player", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let book: Player = test::read_body_json(response).await;
        assert_eq!(book.items().len(), 3);
        assert!(
            book.items()
                .iter()
                .all(|item| { matches!(item, shared::player::PlayerItem::Chords(_)) })
        );
        assert_eq!(book.toc().len(), 3);
        assert_eq!(book.toc()[0].idx, 0);
        assert_eq!(book.toc()[1].idx, 1);
        assert_eq!(book.toc()[2].idx, 2);
        assert_eq!(
            book.toc()[0].background,
            items[1].as_song().unwrap().background.as_deref().cloned()
        );
        assert_eq!(
            book.toc()[0].foreground,
            items[1].as_song().unwrap().foreground.as_deref().cloned()
        );
        assert_eq!(
            book.toc()[2].background,
            items[5].as_song().unwrap().background.as_deref().cloned()
        );
        match &book.items()[0] {
            shared::player::PlayerItem::Chords(item) => {
                assert_eq!(item.capo_shape, Some(SimpleChord::new(10)))
            }
            _ => panic!("expected chords"),
        }

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}/player?view=av", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let av: Player = test::read_body_json(response).await;
        assert_eq!(av.items().len(), 6);
        assert!(matches!(
            av.items()[0],
            shared::player::PlayerItem::Media(_)
        ));
        assert!(matches!(
            av.items()[1],
            shared::player::PlayerItem::Chords(_)
        ));
        assert!(matches!(
            av.items()[2],
            shared::player::PlayerItem::Media(_)
        ));
        assert!(matches!(
            av.items()[3],
            shared::player::PlayerItem::Chords(_)
        ));
        assert!(matches!(
            av.items()[4],
            shared::player::PlayerItem::Media(_)
        ));
        assert!(matches!(
            av.items()[5],
            shared::player::PlayerItem::Chords(_)
        ));
        assert_eq!(
            av.toc()[1].background,
            items[1].as_song().unwrap().background.as_deref().cloned()
        );
        assert_eq!(
            av.toc()[1].foreground,
            items[1].as_song().unwrap().foreground.as_deref().cloned()
        );
        assert_eq!(
            av.toc()[5].background,
            items[5].as_song().unwrap().background.as_deref().cloned()
        );
        match &av.items()[0] {
            shared::player::PlayerItem::Media(item) => {
                assert_eq!(item.id, ready.id);
                assert_eq!(item.title, "Ready video");
            }
            _ => panic!("expected media"),
        }

        let mut updated_items = items.clone();
        if let SetlistItem::Song(link) = &mut updated_items[1] {
            link.background = None;
            link.foreground = None;
        }
        if let SetlistItem::Song(link) = &mut updated_items[3] {
            link.background = Some(Box::new(PlayerBackground {
                preset: 2,
                image: None,
                video: None,
                geometry_overlay: None,
                geometry_overlay_rotated_background: None,
                geometry_overlay_opacity: None,
                geometry_overlay_color: None,
                geometry_overlay_size: None,
                geometry_overlay_thickness: None,
            }));
        }
        let request = test::TestRequest::patch()
            .uri(&format!("/api/v1/setlists/{}", created.id))
            .insert_header(("Authorization", auth.clone()))
            .insert_header(("If-Match", setlist_etag))
            .set_json(serde_json::json!({ "items": updated_items }))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let patched: Setlist = test::read_body_json(response).await;
        assert_eq!(patched.items[1].as_song().unwrap().background, None);
        assert_eq!(
            patched.items[3].as_song().unwrap().background,
            Some(Box::new(PlayerBackground {
                preset: 2,
                image: None,
                video: None,
                geometry_overlay: None,
                geometry_overlay_rotated_background: None,
                geometry_overlay_opacity: None,
                geometry_overlay_color: None,
                geometry_overlay_size: None,
                geometry_overlay_thickness: None,
            }))
        );

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        let after_update: Setlist = test::read_body_json(response).await;
        assert_eq!(after_update.items, updated_items);

        let request = test::TestRequest::delete()
            .uri(&format!("/api/v1/media/{}", ready.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        let after_delete: Setlist = test::read_body_json(response).await;
        assert_eq!(after_delete.items[0].as_media_id(), Some(ready.id.as_str()));
        assert_eq!(after_delete.items[4].as_media_id(), Some(ready.id.as_str()));

        let request = test::TestRequest::get()
            .uri(&format!("/api/v1/setlists/{}/player?view=av", created.id))
            .insert_header(("Authorization", auth.clone()))
            .to_request();
        let response = test::call_service(&app, request).await;
        let av_after: Player = test::read_body_json(response).await;
        assert_eq!(av_after.items().len(), 4);
        assert!(matches!(
            av_after.items()[1],
            shared::player::PlayerItem::Media(_)
        ));
    }
}

#[cfg(test)]
mod collection_membership_http {
    use super::*;
    use actix_web::http::StatusCode;
    use shared::collection::Collection;
    use shared::song::Song;

    #[actix_web::test]
    async fn collection_membership_is_unique_across_create_update_and_transfer() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "collection-membership@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let auth = format!("Bearer {token}");
        let app = test::init_service(build_app(db)).await;

        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/api/v1/collections")
                .insert_header(("Authorization", auth.clone()))
                .set_json(serde_json::json!({
                    "title": "Membership source",
                    "cover": "",
                    "songs": []
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let source: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/api/v1/songs")
                .insert_header(("Authorization", auth.clone()))
                .set_json(serde_json::json!({
                    "collection": source.id.clone(),
                    "not_a_song": false,
                    "blobs": [],
                    "data": { "titles": ["Membership song"], "sections": [] }
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let song: Song = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", source.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        let source_after_create: Collection = test::read_body_json(response).await;
        assert_eq!(source_after_create.songs[0].nr.as_deref(), Some("1"));

        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/api/v1/collections")
                .insert_header(("Authorization", auth.clone()))
                .set_json(serde_json::json!({
                    "title": "Membership create conflict",
                    "cover": "",
                    "songs": [{ "id": song.id.clone() }]
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/api/v1/collections")
                .insert_header(("Authorization", auth.clone()))
                .set_json(serde_json::json!({
                    "title": "Membership target",
                    "cover": "",
                    "songs": []
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let target: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let _: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::put()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth.clone()))
                .insert_header(("If-Match", etag))
                .set_json(serde_json::json!({
                    "title": "Membership target",
                    "cover": "",
                    "songs": [{ "id": song.id.clone() }]
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let _: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::patch()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth.clone()))
                .insert_header(("If-Match", etag))
                .set_json(serde_json::json!({ "songs": [{ "id": song.id.clone() }] }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&format!(
                    "/api/v1/collections/{}/songs/{}/transfer",
                    source.id, song.id
                ))
                .insert_header(("Authorization", auth.clone()))
                .set_json(serde_json::json!({ "target": target.id.clone() }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", source.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        let source_after: Collection = test::read_body_json(response).await;
        assert!(source_after.songs.is_empty());

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        let target_after: Collection = test::read_body_json(response).await;
        assert_eq!(target_after.songs.len(), 1);
        assert_eq!(target_after.songs[0].nr.as_deref(), Some("1"));

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let _: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::put()
                .uri(&format!("/api/v1/collections/{}", target.id))
                .insert_header(("Authorization", auth))
                .insert_header(("If-Match", etag))
                .set_json(serde_json::json!({
                    "title": "Membership target",
                    "cover": "",
                    "songs": [{ "id": song.id.clone() }, { "id": song.id.clone() }]
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let target_with_repeated_link: Collection = test::read_body_json(response).await;
        assert_eq!(target_with_repeated_link.songs.len(), 2);
        assert_eq!(target_with_repeated_link.songs[0].nr, None);
        assert_eq!(target_with_repeated_link.songs[1].nr.as_deref(), Some("2"));
    }

    #[actix_web::test]
    async fn collection_patch_assigns_next_number_to_new_unlabelled_song_links() {
        let db = test_db().await.unwrap();
        let user = create_user(&db, "collection-numbering@test.local")
            .await
            .unwrap();
        let token = create_session_token(&db, user).await.unwrap();
        let auth = format!("Bearer {token}");
        let app = test::init_service(build_app(db)).await;

        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/api/v1/collections")
                .insert_header(("Authorization", auth.clone()))
                .set_json(serde_json::json!({
                    "title": "Numbered collection",
                    "cover": "",
                    "songs": [{ "id": "number_seed", "nr": "8" }]
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let collection: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&format!("/api/v1/collections/{}", collection.id))
                .insert_header(("Authorization", auth.clone()))
                .to_request(),
        )
        .await;
        let etag = response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let _: Collection = test::read_body_json(response).await;

        let response = test::call_service(
            &app,
            test::TestRequest::patch()
                .uri(&format!("/api/v1/collections/{}", collection.id))
                .insert_header(("Authorization", auth))
                .insert_header(("If-Match", etag))
                .set_json(serde_json::json!({
                    "songs": [
                        { "id": "number_seed", "nr": "8" },
                        { "id": "number_added" }
                    ]
                }))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let updated: Collection = test::read_body_json(response).await;
        assert_eq!(updated.songs[1].nr.as_deref(), Some("9"));
    }
}
