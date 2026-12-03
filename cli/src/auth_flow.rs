use std::{process::Command, time::Duration};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use ring::{
    digest::{digest, SHA256},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use url::Url;

use crate::credentials::CachedCredential;

const AUTHORIZATION_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Serialize)]
struct ExchangeRequest<'a> {
    code: &'a str,
    state: &'a str,
    code_verifier: &'a str,
    redirect_uri: &'a str,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    token_type: String,
    expires_at: DateTime<Utc>,
}

struct Callback {
    code: Option<String>,
    error: Option<String>,
}

enum CallbackPage {
    Invalid,
    Completed,
    Cancelled,
}

pub async fn login(base_url: &str) -> Result<CachedCredential, Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let state = random_value()?;
    let verifier = random_value()?;
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()).as_ref());

    let mut authorize_url = server_endpoint(base_url, "/auth/cli/authorize")?;
    authorize_url
        .query_pairs_mut()
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge);
    let authorize_url = authorize_url.to_string();

    eprintln!("Opening the Worship Viewer authorization page in your browser.");
    if !open_browser(&authorize_url) {
        eprintln!("Open this URL to continue sign-in:\n{authorize_url}");
    }

    let callback = tokio::time::timeout(AUTHORIZATION_TIMEOUT, receive_callback(&listener, &state))
        .await
        .map_err(|_| "browser authorization timed out; run `worshipviewer auth login` again")??;

    if callback.error.is_some() {
        return Err("browser authorization was denied or could not be completed".into());
    }
    let code = callback
        .code
        .ok_or("browser callback did not contain an authorization code")?;

    let exchange_url = server_endpoint(base_url, "/auth/cli/exchange")?;
    let response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .post(exchange_url)
        .json(&ExchangeRequest {
            code: &code,
            state: &state,
            code_verifier: &verifier,
            redirect_uri: &redirect_uri,
        })
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!(
            "Worship Viewer rejected the CLI authorization code (HTTP {})",
            response.status()
        )
        .into());
    }
    let token: TokenResponse = response.json().await?;
    if !token.token_type.eq_ignore_ascii_case("bearer")
        || token.access_token.is_empty()
        || token.expires_at <= Utc::now()
    {
        return Err("Worship Viewer returned an invalid CLI session".into());
    }
    Ok(CachedCredential {
        access_token: token.access_token,
        expires_at: token.expires_at,
    })
}

fn server_endpoint(base_url: &str, path: &str) -> Result<Url, Box<dyn std::error::Error>> {
    let base = Url::parse(base_url)?;
    if !matches!(base.scheme(), "http" | "https")
        || base.host_str().is_none()
        || !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err("base URL must be an HTTP(S) URL without embedded credentials".into());
    }
    Ok(base.join(path)?)
}

async fn receive_callback(
    listener: &TcpListener,
    expected_state: &str,
) -> Result<Callback, Box<dyn std::error::Error>> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let request = read_request(&mut stream).await?;
        let Some(line) = request.lines().next() else {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        };
        let mut line_parts = line.split_whitespace();
        if line_parts.next() != Some("GET") {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        }
        let Some(target) = line_parts.next() else {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        };
        let Some(_http_version) = line_parts.next() else {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        };
        let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        };
        if url.path() != "/callback" {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        }
        let params = url.query_pairs().collect::<Vec<_>>();
        if params
            .iter()
            .find(|(key, _)| key == "state")
            .is_none_or(|(_, value)| value != expected_state)
        {
            send_callback_page(&mut stream, CallbackPage::Invalid).await?;
            continue;
        }

        let callback = Callback {
            code: params
                .iter()
                .find(|(key, _)| key == "code")
                .map(|(_, value)| value.to_string()),
            error: params
                .iter()
                .find(|(key, _)| key == "error")
                .map(|(_, value)| value.to_string()),
        };
        let page = if callback.error.is_some() {
            CallbackPage::Cancelled
        } else if callback.code.is_some() {
            CallbackPage::Completed
        } else {
            CallbackPage::Invalid
        };
        send_callback_page(&mut stream, page).await?;
        return Ok(callback);
    }
}

async fn read_request(stream: &mut TcpStream) -> Result<String, Box<dyn std::error::Error>> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while buffer.len() < 8192 {
        let count = stream.read(&mut chunk).await?;
        if count == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..count]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

async fn send_callback_page(
    stream: &mut TcpStream,
    page: CallbackPage,
) -> Result<(), Box<dyn std::error::Error>> {
    let (status, body) = match page {
        CallbackPage::Completed => (
            "200 OK",
            callback_page_html(
                "Authorization complete",
                "Returning you to Worship Viewer. You can return to the terminal.",
                true,
            ),
        ),
        CallbackPage::Cancelled => (
            "200 OK",
            callback_page_html(
                "Authorization cancelled",
                "Returning you to Worship Viewer. You can return to the terminal.",
                true,
            ),
        ),
        CallbackPage::Invalid => (
            "400 Bad Request",
            callback_page_html(
                "Callback not accepted",
                "Return to the terminal and try signing in again.",
                false,
            ),
        ),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

fn callback_page_html(title: &str, message: &str, return_to_app: bool) -> String {
    let script = if return_to_app {
        r#"<script>
          window.close();
          try {
            const previous = new URL(document.referrer);
            if (previous.protocol === 'http:' || previous.protocol === 'https:') {
              const destination = new URL('/collections', previous.origin);
              document.querySelector('#return').href = destination.href;
              document.querySelector('#return').hidden = false;
              setTimeout(() => window.location.replace(destination.href), 350);
            }
          } catch (_) {}
          setTimeout(() => {
            if (document.querySelector('#return').hidden) {
              document.querySelector('#status').textContent = 'Authorization complete. Return to the terminal; close this tab if it stays open.';
              document.querySelector('#close').hidden = false;
            }
          }, 700);
        </script>"#
    } else {
        ""
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title} · Worship Viewer</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#111827;color:#f9fafb;font:16px system-ui,sans-serif}}main{{max-width:28rem;margin:1.5rem;padding:2rem;border:1px solid #374151;border-radius:1rem;background:#1f2937;box-shadow:0 20px 60px #0005}}h1{{margin:0 0 .75rem;font-size:1.5rem}}p{{color:#d1d5db;line-height:1.6}}a,button{{color:#93c5fd}}a[hidden],button[hidden]{{display:none}}button{{padding:.5rem .75rem;border:1px solid #4b5563;border-radius:.5rem;background:transparent;font:inherit;cursor:pointer}}</style></head><body><main><h1>{title}</h1><p id=\"status\">{message}</p><a id=\"return\" hidden>Return to Worship Viewer collections</a><p>You can return to the terminal.</p><button id=\"close\" type=\"button\" onclick=\"window.close()\" hidden>Close tab</button></main>{script}</body></html>"
    )
}

fn random_value() -> Result<String, Box<dyn std::error::Error>> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "secure random generation failed")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn open_browser(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "linux")]
    let result = Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let result = Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let result: Result<std::process::Child, std::io::Error> = Err(std::io::Error::other(
        "automatic browser opening is unavailable on this platform",
    ));

    result.is_ok()
}
