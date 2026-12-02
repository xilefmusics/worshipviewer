# Business logic constraints for monitoring (admin metrics)

## Static

- **BLC-MON-001:** Every HTTP request handled by the backend results in **one** `http_request_audit` row (including `/auth/*`, `/api/docs/*`, and static asset routes), written **asynchronously** with best-effort persistence (logging failures MUST NOT change the HTTP response).
- **BLC-MON-005:** **`GET /api/v1/monitoring/metrics`** exposes one daily metrics entry per UTC calendar day touched by inclusive RFC 3339 `start` and `end` timestamps, and also accepts plain `YYYY-MM-DD` dates for both bounds; access is **admin-only** (same pattern as **BLC-MON-004** for audit logs). Query parameters and response shape are defined in OpenAPI.
- **BLC-MON-007:** Monitoring metrics are cached in the `metrics` table per completed UTC calendar day. Requests calculate and upsert missing completed days through yesterday; today is calculated dynamically when included and MUST NOT be persisted in `metrics`. Internally, the backend maintains reusable daily summary tables for request counts, duration frequencies, per-user request counts, first-seen user dates, and summary-version coverage state so repeated metric calculations can reuse previously derived data. Historical daily summaries are lazily backfilled from raw audit rows only for missing completed days, and the internal live summary for today is used only when the coverage state says the day is fully write-through covered.
- **BLC-MON-008:** Each daily metrics entry contains `daily`, `weekly`, and `monthly` rolling windows. User aggregates MUST NOT expose user or session identities; request distribution metrics store only aggregate request counts. Percentiles remain exact nearest-rank calculations derived from the internal duration-frequency and per-user summary data.
- **BLC-MON-006:** Successful **OTP** and **OIDC** logins produce monitoring/audit records suitable for security review (see `audit_events` tests); failed login attempts SHOULD be auditable where the implementation records them.
- **BLC-MON-002:** Authenticated `/api/v1/*` requests populate the `user` link on the audit row; other requests store no user link. New audit rows do not store session links.
- **BLC-MON-009:** For impersonated requests, `user` is the effective subject; `actor_user` and `impersonation` identify the actor and support session. Raw impersonation credentials are never persisted.
- **BLC-MON-003:** Deleting a user clears its user link on existing audit rows. Deleting a session does not rewrite audit rows; legacy session links are not exposed.
- **BLC-MON-004:** `GET /api/v1/monitoring/http-audit-logs` is **admin-only**: an authenticated non-admin receives **403**; no session receives **401**.

## Notes

- Additional monitoring endpoints (for example monthly active users) SHOULD live under the **`/api/v1/monitoring/`** prefix and follow the same admin-only pattern unless explicitly documented otherwise.
- Public deployment metadata (build version, git commit, production flag) is available unauthenticated at **`GET /api/v1/about`**. The build version uses the same `APP_VERSION` or `VITE_APP_VERSION` override or Git description as the frontend, so both report the same version when built together — see [`backend-resource.md`](../architecture/backend-resource.md).
- Public native installer metadata and downloads are documented in [installers.md](installers.md).
