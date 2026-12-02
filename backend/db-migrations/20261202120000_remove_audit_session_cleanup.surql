-- Stop rewriting historical audit rows when a session is deleted.
-- Keep the legacy field and index until a separately managed cleanup.
REMOVE EVENT IF EXISTS http_request_audit_session_clear ON session;
