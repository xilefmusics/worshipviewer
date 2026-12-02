//! Best-effort browser, operating-system, and device classification for sessions.

use shared::user::{SessionClientInfo, SessionDeviceType};

/// Combine low-detail client hints with the sign-in user agent. Hints are untrusted
/// display metadata, never used for authentication or authorization.
pub fn from_request(req: &actix_web::HttpRequest, native_login: bool) -> Option<SessionClientInfo> {
    let user_agent = req
        .headers()
        .get(actix_web::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok());
    let hint = req
        .cookie("wv_login_client")
        .map(|cookie| cookie.value().to_owned());
    let mut info = from_user_agent(user_agent).unwrap_or(SessionClientInfo {
        browser: None,
        operating_system: None,
        device_type: None,
    });
    if matches!(hint.as_deref(), Some("ipad" | "native-ipad")) && !native_login {
        info.operating_system = Some("iOS".into());
        info.device_type = Some(SessionDeviceType::Tablet);
    }
    if native_login || matches!(hint.as_deref(), Some("native" | "native-ipad")) {
        info.browser = Some("Native".into());
    }
    (info.browser.is_some() || info.operating_system.is_some() || info.device_type.is_some())
        .then_some(info)
}

/// Parse the browser-supplied User-Agent into readable, low-detail session metadata.
/// The raw value is intentionally not retained.
pub fn from_user_agent(user_agent: Option<&str>) -> Option<SessionClientInfo> {
    let user_agent = user_agent?.trim();
    if user_agent.is_empty() {
        return None;
    }

    let lower = user_agent.to_ascii_lowercase();
    let browser = if lower.contains("samsungbrowser/") {
        Some("Samsung Internet")
    } else if lower.contains("edg/") || lower.contains("edga/") || lower.contains("edgios/") {
        Some("Edge")
    } else if lower.contains("opr/") || lower.contains("opera/") {
        Some("Opera")
    } else if lower.contains("fxios/") || lower.contains("firefox/") {
        Some("Firefox")
    } else if lower.contains("crios/") || lower.contains("chrome/") {
        Some("Chrome")
    } else if lower.contains("safari/") && lower.contains("version/") {
        Some("Safari")
    } else {
        None
    };

    let operating_system = if lower.contains("windows") {
        Some("Windows")
    } else if lower.contains("iphone")
        || lower.contains("ipad")
        || lower.contains("ipod")
        || lower.contains("cpu os")
    {
        Some("iOS")
    } else if lower.contains("android") {
        Some("Android")
    } else if lower.contains("cros ") {
        Some("ChromeOS")
    } else if lower.contains("mac os") || lower.contains("macintosh") {
        Some("macOS")
    } else if lower.contains("linux") {
        Some("Linux")
    } else {
        None
    };

    let device_type = if lower.contains("ipad")
        || lower.contains("tablet")
        || (lower.contains("android") && !lower.contains("mobile"))
    {
        Some(SessionDeviceType::Tablet)
    } else if lower.contains("iphone") || lower.contains("ipod") || lower.contains("mobile") {
        Some(SessionDeviceType::Mobile)
    } else if browser.is_some() || operating_system.is_some() {
        Some(SessionDeviceType::Desktop)
    } else {
        None
    };

    let client_info = SessionClientInfo {
        browser: browser.map(str::to_owned),
        operating_system: operating_system.map(str::to_owned),
        device_type,
    };

    (client_info.browser.is_some()
        || client_info.operating_system.is_some()
        || client_info.device_type.is_some())
    .then_some(client_info)
}

#[cfg(test)]
mod tests {
    use super::{from_request, from_user_agent};
    use shared::user::SessionDeviceType;

    #[test]
    fn native_oidc_is_not_mistaken_for_the_system_browser() {
        let req = actix_web::test::TestRequest::default()
            .insert_header((
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0) Chrome/130.0 Safari/537.36",
            ))
            .to_http_request();
        let info = from_request(&req, true).unwrap();
        assert_eq!(info.browser.as_deref(), Some("Native"));
        assert_eq!(info.operating_system.as_deref(), Some("Windows"));
    }

    #[test]
    fn classifies_desktop_browser_os_and_device() {
        let result = from_user_agent(Some(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36",
        ))
        .unwrap();

        assert_eq!(result.browser.as_deref(), Some("Chrome"));
        assert_eq!(result.operating_system.as_deref(), Some("Windows"));
        assert!(matches!(
            result.device_type,
            Some(SessionDeviceType::Desktop)
        ));
    }

    #[test]
    fn classifies_mobile_safari_as_ios() {
        let result = from_user_agent(Some(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 Version/17.0 Mobile/15E148 Safari/604.1",
        ))
        .unwrap();

        assert_eq!(result.browser.as_deref(), Some("Safari"));
        assert_eq!(result.operating_system.as_deref(), Some("iOS"));
        assert!(matches!(
            result.device_type,
            Some(SessionDeviceType::Mobile)
        ));
    }

    #[test]
    fn classifies_android_tablet_without_marking_it_mobile() {
        let result = from_user_agent(Some(
            "Mozilla/5.0 (Linux; Android 13; Tablet) Chrome/120.0 Safari/537.36",
        ))
        .unwrap();

        assert_eq!(result.browser.as_deref(), Some("Chrome"));
        assert_eq!(result.operating_system.as_deref(), Some("Android"));
        assert!(matches!(
            result.device_type,
            Some(SessionDeviceType::Tablet)
        ));
    }

    #[test]
    fn returns_none_for_missing_or_unrecognized_user_agent() {
        assert!(from_user_agent(None).is_none());
        assert!(from_user_agent(Some(" ")).is_none());
        assert!(from_user_agent(Some("unknown client")).is_none());
    }
}
