-- Preserve audit session links when a session is deleted to avoid rewriting its history.
REMOVE EVENT IF EXISTS http_request_audit_session_clear ON session;
