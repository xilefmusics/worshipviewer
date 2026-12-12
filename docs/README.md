# Documentation index

Central map of Worship Viewer engineering docs. User-facing product copy lives in `frontend/app/src/i18n/`.

## Architecture

| Document | Description |
|----------|-------------|
| [backend-request-flow.md](architecture/backend-request-flow.md) | HTTP request path, logging, audit events |
| [backend-resource.md](architecture/backend-resource.md) | Per-resource layered pattern (DTO → repo → service → REST) |
| [frontend-navigation-graph.md](architecture/frontend-navigation-graph.md) | SPA routes, overlays, and transitions |
| [frontend-user-flows.md](architecture/frontend-user-flows.md) | Product flow catalog |
| [room-message-contract.md](architecture/room-message-contract.md) | Fixed-pool room messages, replay, presence, and persistence behavior |
| [search-contract.md](architecture/search-contract.md) | List `q` search — API vs client surfaces |
| [frontend-error-ux.md](architecture/frontend-error-ux.md) | Problem → toast/banner/inline taxonomy |
| [offline-export-import-security.md](architecture/offline-export-import-security.md) | Chord HTML trust boundary, offline cache, export policy |
| [i18n-locale-policy.md](architecture/i18n-locale-policy.md) | Locale persistence, browser mode, RTL deferral |

## API & constraints

| Document | Description |
|----------|-------------|
| [openapi.json](openapi.json) | **Canonical** OpenAPI 3 schema (copies in `backend/` and `frontend/app/src/api/`) |
| [business-logic-constraints/](business-logic-constraints/) | BLC-* rules per resource |
| [business-logic-constraints/room.md](business-logic-constraints/room.md) | Room roles, credentials, lifecycle, and realtime protocol |
| [business-logic-constraints/media.md](business-logic-constraints/media.md) | Media lifecycle, URL normalization, ownership, and ACL rules |
| [business-logic-constraints/audio-samples.md](business-logic-constraints/audio-samples.md) | Authenticated click, cue, and pad sample downloads |
| [business-logic-constraints/impersonation.md](business-logic-constraints/impersonation.md) | Audited admin impersonation identity, cookie, ACL, and revocation rules |
| [api-breaking-2-0.md](api-breaking-2-0.md) | API 2.0 migration notes (referenced from OpenAPI) |

## Data & operations

| Document | Description |
|----------|-------------|
| [data-integrity/backup-restore.md](data-integrity/backup-restore.md) | Backup, restore, rollback policy |
| [data-integrity/legacy-upgrade.md](data-integrity/legacy-upgrade.md) | SurrealDB 2.6.5 → 3.x story |
| [data-integrity/forward-only-migrations.md](data-integrity/forward-only-migrations.md) | Migration residue cleanup |
| [data-integrity/regression-tests.md](data-integrity/regression-tests.md) | Planned data-integrity test suite |
| [ops/README.md](ops/README.md) | Deploy verify, triage, incident response (ops runbooks) |
| [ops/alerting.md](ops/alerting.md) | Cloud Logging filters and alert signals |

## Observability & logging

| Document | Description |
|----------|-------------|
| [logging-review.md](logging-review.md) | Canonical log fields and audit event catalog |
| [architecture/room-realtime.md](architecture/room-realtime.md) | Room HTTP/WebSocket flow, ordered messages, and deployment boundary |
| [business-logic-constraints/monitoring.md](business-logic-constraints/monitoring.md) | HTTP audit and admin metrics BLCs |

## Licensing & third party

| Document | Description |
|----------|-------------|
| [../NOTICE](../NOTICE) | Aggregated third-party attribution |
| [licensing/surrealdb-bsl.md](licensing/surrealdb-bsl.md) | SurrealDB BSL deployment notes |
| [licensing/docker-scratch-libs.md](licensing/docker-scratch-libs.md) | Redistributed glibc/OpenSSL in `scratch` images |
| [licensing/non-standard-crates.md](licensing/non-standard-crates.md) | `ring` and other non-MIT/Apache deps |
| [branding.md](branding.md) | Rubik font (OFL) and self-hosted assets |

## Future work

| Document | Description |
|----------|-------------|
| [future-epics/gaps.md](future-epics/gaps.md) | Known gaps vs future epics (audio blobs, realtime sessions, etc.) |

## Repository entry points

- [README.md](../README.md) — local dev, Docker, CLI
- [CONTRIBUTING.md](../CONTRIBUTING.md) — PR checklist, OpenAPI regen, migrations, e2e (local)
- [../scripts/verify-ci.sh](../scripts/verify-ci.sh) — local CI parity script
- [CHANGELOG.md](../CHANGELOG.md) — release notes process
- [testing/e2e-coverage.md](testing/e2e-coverage.md) — Playwright flow matrix and gaps
- [backend/db-migrations/README.md](../backend/db-migrations/README.md) — SurrealQL migrations
