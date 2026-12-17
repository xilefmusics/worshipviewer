mod audio;
mod offline_media;
mod presentation;

use std::sync::{Mutex, OnceLock};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use cookie::{Cookie, SameSite};
use keyring::Entry;
use reqwest::{Client, StatusCode, redirect::Policy};
use ring::digest::{SHA256, digest};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_deep_link::DeepLinkExt;
use url::Url;
use uuid::Uuid;

const APP_ORIGIN: &str = "https://app.worshipviewer.com";
const KEYRING_SERVICE: &str = "com.worshipviewer.app";
const KEYRING_ACCOUNT: &str = "pending-native-google-login";
const AUTH_ERROR_EVENT: &str = "native-auth-error";

static SEEN_NATIVE_STATE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

#[derive(Serialize)]
struct NativeExchangeRequest<'a> {
    code: &'a str,
    state: &'a str,
    code_verifier: &'a str,
}

#[derive(Serialize, serde::Deserialize)]
struct PendingLogin {
    state: String,
    verifier: String,
}

#[tauri::command]
async fn start_native_google_login(window: WebviewWindow) -> Result<(), String> {
    let origin = app_origin(&window)?;
    let state = Uuid::new_v4().simple().to_string();
    let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()).as_ref());

    let pending = serde_json::to_string(&PendingLogin {
        state: state.clone(),
        verifier,
    })
    .map_err(|_| "could not prepare Google sign-in".to_owned())?;
    credential_entry()?
        .set_password(&pending)
        .map_err(|_| "could not access the system credential store".to_owned())?;

    let mut login_url = origin;
    login_url.set_path("/auth/native/login");
    login_url
        .query_pairs_mut()
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge);

    tauri_plugin_opener::open_url(login_url.as_str(), None::<&str>)
        .map_err(|_| "could not open the system browser".to_owned())
}

fn is_debug_app_origin(current: &Url, dev_url: Option<&Url>) -> bool {
    cfg!(debug_assertions)
        && current.scheme() == "http"
        && matches!(current.host_str(), Some("127.0.0.1" | "localhost"))
        && dev_url.is_some_and(|url| current.origin() == url.origin())
}

fn is_production_app_origin(current: &Url) -> bool {
    current.scheme() == "https" && current.host_str() == Some("app.worshipviewer.com")
}

fn is_tauri_app_origin(current: &Url) -> bool {
    (current.scheme() == "tauri"
        && current.host_str() == Some("localhost")
        && current.port().is_none())
        || (matches!(current.scheme(), "http" | "https")
            && current.host_str() == Some("tauri.localhost")
            && current.port().is_none())
}

fn trusted_app_origin(window: &WebviewWindow) -> Result<(), String> {
    let current = window
        .url()
        .map_err(|_| "could not identify the app origin".to_owned())?;

    if is_debug_app_origin(&current, window.config().build.dev_url.as_ref())
        || is_production_app_origin(&current)
        || is_tauri_app_origin(&current)
    {
        return Ok(());
    }

    Err("This app command is unavailable from this page".to_owned())
}

fn app_origin(window: &WebviewWindow) -> Result<Url, String> {
    let current = window
        .url()
        .map_err(|_| "could not identify the app origin".to_owned())?;

    if is_debug_app_origin(&current, window.config().build.dev_url.as_ref()) {
        let mut origin = current;
        origin.set_path("/");
        origin.set_query(None);
        origin.set_fragment(None);
        return Ok(origin);
    }

    if is_production_app_origin(&current) || is_tauri_app_origin(&current) {
        return Url::parse(APP_ORIGIN).map_err(|_| "invalid app origin".to_owned());
    }

    Err("Google sign-in is unavailable from this page".to_owned())
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::{Url, is_debug_app_origin};

    #[test]
    fn debug_origin_matches_the_configured_loopback_host_and_port() {
        let configured = Url::parse("http://127.0.0.1:7773").unwrap();
        let same_origin = Url::parse("http://127.0.0.1:7773/player?type=song").unwrap();
        assert!(is_debug_app_origin(&same_origin, Some(&configured)));
        assert!(!is_debug_app_origin(&same_origin, None));

        for other in [
            "http://127.0.0.1:5173",
            "http://localhost:7773",
            "https://127.0.0.1:7773",
        ] {
            assert!(!is_debug_app_origin(
                &Url::parse(other).unwrap(),
                Some(&configured)
            ));
        }

        let remote = Url::parse("http://example.test:7773").unwrap();
        assert!(!is_debug_app_origin(&remote, Some(&remote)));
    }
}

fn credential_entry() -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|_| "could not access the system credential store".to_owned())
}

fn clear_pending_login(state: &str) {
    let Ok(entry) = credential_entry() else {
        return;
    };
    let Ok(pending_json) = entry.get_password() else {
        return;
    };
    let Ok(pending) = serde_json::from_str::<PendingLogin>(&pending_json) else {
        return;
    };
    if pending.state == state {
        let _ = entry.delete_credential();
    }
}

fn handle_deep_link(app: &AppHandle, url: Url) {
    if url.scheme() != "worshipviewer"
        || url.host_str() != Some("auth")
        || url.path() != "/callback"
    {
        return;
    }

    let mut code = None;
    let mut state = None;
    let mut failed = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" if code.is_none() => code = Some(value.into_owned()),
            "state" if state.is_none() => state = Some(value.into_owned()),
            "error" => failed = true,
            _ => {}
        }
    }

    let Some(state) = state else {
        emit_auth_error(app);
        return;
    };
    if !pending_login_matches(&state) {
        return;
    }
    if !remember_callback_state(&state) {
        return;
    }

    if failed {
        clear_pending_login(&state);
        emit_auth_error(app);
        return;
    }

    let Some(code) = code else {
        clear_pending_login(&state);
        emit_auth_error(app);
        return;
    };

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if exchange_native_code(&app, &code, &state).await.is_err() {
            clear_pending_login(&state);
            emit_auth_error(&app);
        }
    });
}

fn pending_login_matches(state: &str) -> bool {
    credential_entry()
        .and_then(|entry| {
            entry
                .get_password()
                .map_err(|_| "no pending login".to_owned())
        })
        .and_then(|value| {
            serde_json::from_str::<PendingLogin>(&value)
                .map_err(|_| "invalid pending login".to_owned())
        })
        .is_ok_and(|pending| pending.state == state)
}

fn remember_callback_state(state: &str) -> bool {
    let seen = SEEN_NATIVE_STATE.get_or_init(|| Mutex::new(None));
    seen.lock()
        .map(|mut seen_state| {
            if seen_state.as_deref() == Some(state) {
                false
            } else {
                *seen_state = Some(state.to_owned());
                true
            }
        })
        .unwrap_or(false)
}

async fn exchange_native_code(app: &AppHandle, code: &str, state: &str) -> Result<(), ()> {
    let pending_json = credential_entry()
        .and_then(|entry| {
            entry
                .get_password()
                .map_err(|_| "no pending login".to_owned())
        })
        .map_err(|_| ())?;
    let pending: PendingLogin = serde_json::from_str(&pending_json).map_err(|_| ())?;
    if pending.state != state {
        return Err(());
    }

    let window = app.get_webview_window("main").ok_or(())?;
    let origin = app_origin(&window).map_err(|_| ())?;
    let mut exchange_url = origin;
    exchange_url.set_path("/auth/native/exchange");
    exchange_url.set_query(None);
    let secure_origin = exchange_url.scheme() == "https";
    let app_host = exchange_url.host_str().ok_or(())?.to_owned();

    let client = Client::builder()
        .redirect(Policy::none())
        .build()
        .map_err(|_| ())?;
    let response = client
        .post(exchange_url)
        .json(&NativeExchangeRequest {
            code,
            state,
            code_verifier: &pending.verifier,
        })
        .send()
        .await
        .map_err(|_| ())?;
    if response.status() != StatusCode::NO_CONTENT {
        return Err(());
    }

    let cookie_header = response
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .ok_or(())?;
    let mut cookie = Cookie::parse(cookie_header.to_owned())
        .map_err(|_| ())?
        .into_owned();
    if !cookie.http_only().unwrap_or(false)
        || cookie.path() != Some("/")
        || cookie.same_site() != Some(SameSite::Lax)
        || (secure_origin && !cookie.secure().unwrap_or(false))
    {
        return Err(());
    }

    // WKHTTPCookieStore requires a domain when constructing a cookie. The server
    // intentionally returns a host-only session cookie, so attach the exact app
    // host for the native webview handoff.
    if cookie.domain().is_some_and(|cookie_domain| {
        !cookie_domain
            .trim_start_matches('.')
            .eq_ignore_ascii_case(&app_host)
    }) {
        return Err(());
    }
    cookie.set_domain(app_host);

    window.set_cookie(cookie).map_err(|_| ())?;
    if let Ok(entry) = credential_entry() {
        let _ = entry.delete_credential();
    }
    window.reload().map_err(|_| ())?;
    Ok(())
}

fn emit_auth_error(app: &AppHandle) {
    let _ = app.emit(AUTH_ERROR_EVENT, ());
}

pub fn run() {
    let builder = tauri::Builder::default()
        // This plugin must be first so protocol launches are forwarded into the running app.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            for arg in args {
                if let Ok(url) = Url::parse(&arg) {
                    handle_deep_link(app, url);
                }
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .manage(presentation::Outputs::default())
        .invoke_handler(tauri::generate_handler![
            start_native_google_login,
            audio::audio_output_devices,
            audio::audio_sample_buffer_settings,
            audio::audio_sample_set_buffer_frames,
            audio::audio_sample_prepare,
            audio::audio_sample_set_song,
            audio::audio_sample_set_output_routes,
            audio::audio_sample_set_mix,
            audio::audio_sample_set_pad,
            audio::audio_sample_set_pad_brightness,
            audio::audio_sample_set_pad_attack,
            audio::audio_sample_set_pad_release,
            audio::audio_sample_set_click_mode,
            audio::audio_sample_load_song_track,
            audio::audio_sample_toggle,
            audio::audio_sample_stop_track,
            audio::audio_sample_play_track_with_key_and_bpm,
            audio::audio_sample_jump_to_section,
            audio::audio_sample_state,
            audio::audio_play_uploaded_media,
            audio::audio_play_timer_media,
            audio::audio_control,
            audio::audio_stop,
            audio::audio_stop_timer,
            audio::audio_playback_state,
            offline_media::cache_offline_media_asset,
            offline_media::offline_media_asset_path,
            offline_media::remove_offline_media_asset,
            offline_media::clear_offline_media_cache,
            offline_media::open_offline_media_folder,
            presentation::presentation_displays,
            presentation::presentation_start,
            presentation::presentation_ready,
            presentation::presentation_stop,
            presentation::presentation_outputs
        ]);

    builder
        .setup(|app| {
            app.manage(audio::AudioManager::new(app.handle()));

            #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
            app.deep_link().register_all()?;

            if let Some(urls) = app.deep_link().get_current()? {
                for url in urls {
                    handle_deep_link(app.handle(), url);
                }
            }

            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    handle_deep_link(&handle, url.clone());
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run Worship Viewer desktop app");
}
