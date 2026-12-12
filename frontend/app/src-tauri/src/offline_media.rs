use std::{
    fs::{self, File},
    io::Write,
    net::IpAddr,
    path::{Path, PathBuf},
};

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::process::Command;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use cookie::Cookie;
use reqwest::{Client, redirect::Policy};
use ring::digest::{SHA256, digest};
use tauri::{AppHandle, Manager, WebviewWindow};
use url::Url;
use uuid::Uuid;

const CACHE_DIRECTORY: &str = "media-cache";

#[tauri::command]
pub async fn cache_offline_media_asset(
    window: WebviewWindow,
    media_id: String,
    asset_id: String,
) -> Result<String, String> {
    let url = authorized_asset_url(&window, &media_id, &asset_id)?;
    let app = window.app_handle();
    if let Some(path) = find_cached_media_asset_path(app, &asset_id)? {
        return Ok(path.to_string_lossy().into_owned());
    }

    let webview_host = window
        .url()
        .ok()
        .and_then(|current| current.host_str().map(str::to_owned));
    let cookies = window.cookies().map_err(|error| error.to_string())?;
    let cookie_header = cookies
        .iter()
        .filter(|cookie| cookie_applies_to_url_for_host(cookie, &url, webview_host.as_deref()))
        .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
        .collect::<Vec<_>>()
        .join("; ");
    let client = Client::builder()
        .redirect(Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let mut response = client
        .get(url.as_str())
        .header(reqwest::header::COOKIE, cookie_header)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Could not load media for offline playback ({})",
            response.status()
        ));
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let directory = cache_directory(app)?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let stem = asset_file_stem(&asset_id);
    let temporary_path = directory.join(format!(".{stem}-{}.part", Uuid::new_v4().simple()));

    let result = async {
        let mut file = File::create(&temporary_path).map_err(|error| error.to_string())?;
        let mut total_bytes = 0_u64;
        let mut file_header = Vec::with_capacity(4096);
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            total_bytes += chunk.len() as u64;
            let header_bytes = 4096_usize
                .saturating_sub(file_header.len())
                .min(chunk.len());
            file_header.extend_from_slice(&chunk[..header_bytes]);
            file.write_all(&chunk).map_err(|error| error.to_string())?;
        }
        if total_bytes == 0 {
            return Err("The media file is empty.".to_owned());
        }
        file.flush().map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);

        let extension = extension_for_asset(&content_type, &file_header);
        let final_path = directory.join(format!("{stem}.{extension}"));
        remove_cached_media_asset_files(&directory, &stem)?;
        fs::rename(&temporary_path, &final_path).map_err(|error| error.to_string())?;
        Ok(final_path.to_string_lossy().into_owned())
    }
    .await;

    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

#[tauri::command]
pub fn offline_media_asset_path(
    window: WebviewWindow,
    asset_id: String,
) -> Result<Option<String>, String> {
    authorize_window(&window)?;
    Ok(
        find_cached_media_asset_path(window.app_handle(), &asset_id)?
            .map(|path| path.to_string_lossy().into_owned()),
    )
}

#[tauri::command]
pub fn remove_offline_media_asset(window: WebviewWindow, asset_id: String) -> Result<(), String> {
    authorize_window(&window)?;
    let directory = cache_directory(window.app_handle())?;
    remove_cached_media_asset_files(&directory, &asset_file_stem(&asset_id))
}

#[tauri::command]
pub fn clear_offline_media_cache(window: WebviewWindow) -> Result<(), String> {
    authorize_window(&window)?;
    let directory = cache_directory(window.app_handle())?;
    match fs::remove_dir_all(directory) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub fn open_offline_media_folder(window: WebviewWindow) -> Result<(), String> {
    authorize_window(&window)?;
    let directory = cache_directory(window.app_handle())?;
    if !directory.is_dir() {
        return Err("The offline media cache folder is unavailable.".into());
    }
    open_in_file_manager(&directory)
}

#[cfg(target_os = "macos")]
fn open_in_file_manager(directory: &Path) -> Result<(), String> {
    Command::new("open")
        .arg(directory)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
fn open_in_file_manager(directory: &Path) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(directory)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn open_in_file_manager(directory: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(directory)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn open_in_file_manager(_directory: &Path) -> Result<(), String> {
    Err("Opening the offline media cache folder is unsupported on this platform.".into())
}

pub fn find_cached_media_asset_path(
    app: &AppHandle,
    asset_id: &str,
) -> Result<Option<PathBuf>, String> {
    let directory = cache_directory(app)?;
    let stem = asset_file_stem(asset_id);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };

    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.is_file()
            && path.file_stem().and_then(|value| value.to_str()) == Some(stem.as_str())
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn authorized_asset_url(
    window: &WebviewWindow,
    media_id: &str,
    asset_id: &str,
) -> Result<Url, String> {
    authorize_window(window)?;
    if media_id.is_empty() || asset_id.is_empty() || media_id.len() > 128 || asset_id.len() > 128 {
        return Err("Invalid media identifier".into());
    }
    let mut url = super::app_origin(window)?;
    url.path_segments_mut()
        .map_err(|_| "Invalid media service URL".to_owned())?
        .extend(["api", "v1", "media", media_id, "assets", asset_id, "data"]);
    Ok(url)
}

fn authorize_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Offline media caching is unavailable in this window".into());
    }
    super::trusted_app_origin(window).map(|_| ())
}

fn cache_directory(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?
        .join(CACHE_DIRECTORY))
}

fn asset_file_stem(asset_id: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, asset_id.as_bytes()).as_ref())
}

fn extension_for_asset(content_type: &str, file_header: &[u8]) -> &'static str {
    match content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/svg+xml" => "svg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "application/pdf" => "pdf",
        "video/mp4" => "mp4",
        "video/mpeg" => "mpeg",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/x-msvideo" => "avi",
        "video/x-ms-wmv" => "wmv",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/aac" => "aac",
        "audio/amr" => "amr",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        "audio/ogg" => "ogg",
        _ => sniff_extension(file_header),
    }
}

fn sniff_extension(file_header: &[u8]) -> &'static str {
    if file_header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "png";
    }
    if file_header.starts_with(b"\xff\xd8\xff") {
        return "jpg";
    }
    if file_header.starts_with(b"GIF87a") || file_header.starts_with(b"GIF89a") {
        return "gif";
    }
    if file_header.starts_with(b"RIFF") && file_header.get(8..12) == Some(b"WEBP") {
        return "webp";
    }
    if file_header.starts_with(b"RIFF") && file_header.get(8..12) == Some(b"WAVE") {
        return "wav";
    }
    if file_header.starts_with(b"FORM")
        && matches!(file_header.get(8..12), Some(b"AIFF") | Some(b"AIFC"))
    {
        return "aiff";
    }
    if file_header.starts_with(b"fLaC") {
        return "flac";
    }
    if file_header.starts_with(b"OggS") {
        return "ogg";
    }
    if file_header.starts_with(b"ID3") || file_header.starts_with(&[0xff, 0xfb]) {
        return "mp3";
    }
    if file_header.get(4..8) == Some(b"ftyp") {
        return "mp4";
    }
    if file_header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return "webm";
    }
    if file_header.starts_with(b"%PDF-") {
        return "pdf";
    }
    let prefix = String::from_utf8_lossy(file_header)
        .trim_start()
        .to_ascii_lowercase();
    if prefix.starts_with("<svg")
        || (prefix.starts_with("<?xml") && prefix.contains("<svg"))
        || prefix.starts_with("<!doctype svg")
    {
        return "svg";
    }
    "bin"
}

fn remove_cached_media_asset_files(directory: &Path, stem: &str) -> Result<(), String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_file() && path.file_stem().and_then(|value| value.to_str()) == Some(stem) {
            fs::remove_file(path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn cookie_applies_to_url_for_host(
    cookie: &Cookie<'_>,
    url: &Url,
    webview_host: Option<&str>,
) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host_matches = match cookie.domain() {
        Some(raw_domain) => {
            let domain = raw_domain.trim_start_matches('.');
            host.eq_ignore_ascii_case(domain)
                || (raw_domain.starts_with('.')
                    && host
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{}", domain.to_ascii_lowercase())))
        }
        // A host-only cookie applies to the host that served the current webview.
        None => webview_host.is_some_and(|webview_host| host.eq_ignore_ascii_case(webview_host)),
    };
    if !host_matches {
        return false;
    }

    let request_path = url.path();
    let cookie_path = cookie
        .path()
        .filter(|path| path.starts_with('/'))
        .unwrap_or("/");
    let path_matches = request_path == cookie_path
        || request_path
            .strip_prefix(cookie_path)
            .is_some_and(|suffix| cookie_path.ends_with('/') || suffix.starts_with('/'));
    if !path_matches {
        return false;
    }

    if !cookie.secure().unwrap_or(false) || url.scheme() == "https" {
        return true;
    }

    let local_host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || local_host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}
