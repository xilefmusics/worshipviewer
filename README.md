# Worship Viewer

A tool to help you lead worship — then step aside when the Spirit takes over.  
Its main job is to manage and display digital sheet music; planned work and ideas are tracked in [GitHub issues](https://github.com/xilefmusics/worshipviewer/issues).

## Table of contents

- [Repository layout](#repository-layout)
- [Main principles](#main-principles)
- [Try it out](#try-it-out)
- [Desktop app](#desktop-app)
- [Local development](#local-development)
- [Frontend tests](#frontend-tests)
- [Backend configuration](#backend-configuration)
- [Command-line interface (CLI)](#command-line-interface-cli)
- [Contribute](#contribute)
- [License](#license)

## Repository layout

Rust crates are **standalone** (there is no root `Cargo.toml`):

| Crate         | Path                                                               | Role                                                |
| ------------- | ------------------------------------------------------------------ | --------------------------------------------------- |
| Backend API   | [`backend/`](backend/)                                             | Actix HTTP server, SurrealDB, static SPA            |
| CLI           | [`cli/`](cli/)                                                     | `worshipviewer` terminal client                     |
| Shared DTOs   | [`shared/`](shared/)                                               | Types used by backend, CLI, and WASM                |
| Frontend      | [`frontend/`](frontend/)                                           | pnpm monorepo; Vite SPA in `frontend/app/`          |
| Chordlib WASM | [`frontend/crates/chordlib-wasm/`](frontend/crates/chordlib-wasm/) | WASM wrapper around the external **chordlib** crate |

Toolchain: **Rust 1.98.1** ([`rust-toolchain.toml`](rust-toolchain.toml)), **Node 26**, **pnpm 12.6.0**.

## Main principles

1. **Single source of truth**: You have one source (your song definition) to render sheets, display slides, sample click and cue tracks, and more. Each member of your worship team sees the same song entities; once the song exists, everyone gets the same material in the format they need.
2. **Be prepared but stay flexible**: Plan a set down to the beat, but break out whenever the Holy Spirit leads — or run a fully spontaneous session.
3. **All for His glory**: The app exists to worship and glorify the one true God: the Father, the Son, and the Holy Spirit.

## Try it out

Create your free account at [app.worshipviewer.com](https://app.worshipviewer.com).

Or run the published image locally (see [Local development](#local-development) to build from source):

```bash
docker run --rm -p 8080:8080 ghcr.io/xilefmusics/worshipviewer:latest
```

**Platform:** The image on GHCR is **linux/amd64**. On Apple Silicon or other **arm64** hosts, Docker may report _no matching manifest_; use emulation when needed:

```bash
docker run --rm -p 8080:8080 --platform linux/amd64 ghcr.io/xilefmusics/worshipviewer:latest
```

## Desktop app

Install the native desktop app for macOS, Windows, or Linux from the [latest release](https://github.com/xilefmusics/worshipviewer/releases/latest). See the [desktop app guide](docs/desktop-app.md) for platform packages, sign-in, and update details. The desktop app requires an internet connection.

## Local development

The React frontend lives in [`frontend/`](frontend/) (pnpm monorepo with a Vite SPA in `frontend/app/`). In production and in the Docker image, the backend serves the built SPA from the same origin as `/api`, `/auth`, and the remote MCP OAuth/resource endpoints.

For local dev, run the **Vite dev server** and let it **proxy** API and MCP traffic to your chosen backend. Leave **`VITE_API_BASE_URL` unset** (empty) so the browser stays same-origin with the dev server.

### Install prerequisites

**Frontend** (Node.js 26 + pnpm 12):

```bash
npm install --global pnpm@12.6.0
pnpm -C frontend install
```

**Chordlib WASM** (built automatically by `pnpm install`; required for song editor and player preview):

```bash
rustup target add wasm32-unknown-unknown
curl -fsSL https://rustwasm.github.io/wasm-pack/installer/init.sh | VERSION=0.15.0 sh
```

**Backend** (optional for frontend-only UI work against production):

Install Rust with [rustup](https://rustup.rs/). The repository's
[`rust-toolchain.toml`](rust-toolchain.toml) selects the required Rust version.

The Docker image is built with **Rust 1.98.1**, **Node.js 26**, **pnpm 12.6.0**, and **wasm-pack 0.15.0** (see the root [`Dockerfile`](Dockerfile)).

### Backend startup options

Choose one of these backend setups.

#### Option 1: Local backend with ephemeral data

Best for quick UI work and smoke testing.

```bash
cd backend && \
  INITIAL_ADMIN_USER_EMAIL="admin@example.com" \
  INITIAL_ADMIN_USER_TEST_SESSION=true \
  cargo run
```

Default listen address is `127.0.0.1:8080`. The initial admin session id is `admin`.

#### Option 2: Local backend with persistent SurrealDB

Best when you want data to survive backend restarts.

```bash
# Start the database as a separate process
docker run --rm -p 8000:8000 surrealdb/surrealdb:v3.2.4 start --log debug --user root --pass root memory

# Create a database user for the backend (run from the repo root)
token=$(curl -sS -X POST http://127.0.0.1:8000/signin \
  -H 'Content-Type: application/json' \
  -d '{"user":"root","pass":"root"}' | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')

curl -sS -X POST http://127.0.0.1:8000/sql \
  -H "Authorization: Bearer $token" \
  --data-binary 'USE NS main DB main; DEFINE USER app ON DATABASE PASSWORD "app" ROLES OWNER;'

# Start the backend connected to that database user
cd backend && \
  INITIAL_ADMIN_USER_EMAIL="admin@example.com" \
  INITIAL_ADMIN_USER_TEST_SESSION=true \
  DB_ADDRESS="ws://localhost:8000" \
  DB_USERNAME="app" \
  DB_PASSWORD="app" \
  cargo run
```

### Frontend startup options

Choose one of these frontend setups, then start the backend in a second terminal if you need local API access.

#### Option 1: Frontend against the local backend

Best for normal local development.

```bash
pnpm -C frontend dev
```

Open the URL Vite prints (default `http://127.0.0.1:5173`). The dev server proxies `/api`, `/auth`, the OAuth discovery and protocol endpoints to `http://127.0.0.1:8080` by default, so browser consent and session cookies behave like production. Set `PUBLIC_BASE_URL=http://127.0.0.1:5173` for local MCP OAuth discovery.

To override the proxy target for a local backend, create `frontend/app/.env.development.local`:

```bash
VITE_DEV_PROXY_TARGET=http://127.0.0.1:8080
```

#### Option 2: Frontend against the production backend

Useful for UI work against live data.

```bash
VITE_DEV_PROXY_TARGET=https://app.worshipviewer.com pnpm -C frontend dev
```

**Caveats:**

- The Vite proxy avoids browser CORS issues (the backend does not emit CORS headers).
- **Session cookies from production will not authenticate localhost** (they are domain-bound). Use this for read-only UI checks or public endpoints; for full auth flows, use the local backend options above or log in on [app.worshipviewer.com](https://app.worshipviewer.com) directly.
- Do **not** set `VITE_API_BASE_URL` for normal dev - reserve it for exceptional cross-origin setups that require explicit backend alignment (CORS, cookies, HTTPS).

### Single-process / production-like local run

Mirrors the Docker deployment model (backend serves the built SPA):

```bash
pnpm -C frontend build
cd backend && \
  INITIAL_ADMIN_USER_EMAIL="admin@example.com" \
  INITIAL_ADMIN_USER_TEST_SESSION=true \
  STATIC_DIR=../frontend/app/dist \
  cargo run
```

Open `http://127.0.0.1:8080` — one process serves both API and SPA.

The in-app song editor expects **ChordPro** text (via **chordlib**). To import from **Ultimate Guitar**, save the tab page in your browser and paste the HTML into the song editor source — it converts to Worship Pro automatically. **Ultimate Guitar is not fetched over HTTP** by the app.

**Production safety:** The backend **refuses to start** if `INITIAL_ADMIN_USER_TEST_SESSION` is set while `WORSHIP_PRODUCTION` is true or `RUST_ENV=production`. Do not enable the test session in production.

**Logs:** The backend uses [`tracing`](https://docs.rs/tracing). Set [`RUST_LOG`](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html) for verbosity (for example `RUST_LOG=backend=debug,surrealdb=info`). Use `LOG_FORMAT=json` for newline-delimited JSON on stdout (also the default when `WORSHIP_PRODUCTION=true` or `RUST_ENV=production`). Incoming `traceparent` may supply the span id used as `X-Request-Id` and the `request_id` field on the per-request span. See [`docs/architecture/backend-request-flow.md`](docs/architecture/backend-request-flow.md) for full logging and audit-event notes.

### Frontend tests

The SPA in `frontend/app/` has two automated UI layers:

- **Vitest** — fast unit tests (`environment: node`) and component tests (`jsdom` + Testing Library).
- **Playwright** — browser end-to-end tests against a locally started **`vite preview`** server (production build).

Both run from the frontend workspace. Install prerequisites above (Node 26, pnpm 12.6.0, wasm-pack 0.15.0) and dependencies once:

```bash
pnpm -C frontend install
```

#### Unit and component tests (Vitest)

```bash
pnpm -C frontend test                              # unit + component projects
pnpm -C frontend --filter app test:unit            # logic-only unit tests only
pnpm -C frontend --filter app test:components      # jsdom component tests only
pnpm -C frontend --filter app test:watch           # watch mode
```

Some unit tests import **chordlib WASM**; run `pnpm -C frontend build:wasm` if you see missing-module errors.

#### End-to-end tests (Playwright)

E2E serves the **built** app (`frontend/app/dist/`). By default Playwright starts **`vite preview`** on port **4173** for specs that stub the API in-browser. Specs that need a real backend use port **8788** via [`frontend/app/e2e/serve-backend.mjs`](frontend/app/e2e/serve-backend.mjs) (see individual test files).

Build first, then run Playwright:

```bash
pnpm -C frontend build
pnpm -C frontend test:e2e
```

First time on a machine, install the Chromium browser Playwright uses:

```bash
pnpm -C frontend --filter app e2e:install
```

Other useful commands:

```bash
pnpm -C frontend --filter app test:e2e:ui           # interactive Playwright UI
pnpm -C frontend --filter app exec playwright show-report   # open last HTML report
```

The hello-world e2e specs **stub `GET /api/v1/users/me` in the browser** (401 = logged out), so no backend is required for those tests. Backend-backed specs expect a server on **`http://127.0.0.1:8788`** unless configured otherwise. If you already have a preview server on port 4173, Playwright reuses it locally (not in CI).

## Backend configuration

Configuration is driven by environment variables (uppercase names matching the `Settings` struct in [`backend/src/settings.rs`](backend/src/settings.rs), loaded with [`envy`](https://crates.io/crates/envy)). On startup, `Settings::from_env` also loads `backend/.env` and `.env.local` if they exist (process environment still wins). Copy [`backend/.env.example`](backend/.env.example) to `backend/.env` and run `cargo run` from `backend/` — no extra exports required. Highlights:

- **HTTP:** `HOST`, `PORT` (defaults: `127.0.0.1`, `8080`).
- **Cookies / session:** `POST_LOGIN_PATH`, `COOKIE_NAME`, `COOKIE_SECURE`, `SESSION_TTL_SECONDS`, `IMPERSONATION_ENABLED` (opt-in; defaults to `false`). `COOKIE_SECURE=false` supports local HTTP development; production startup requires `COOKIE_SECURE=true`. When enabled, the admin users page can start audited browser support sessions; disabling it at startup invalidates existing records.
- **OTP email:** `OTP_TTL_SECONDS`, `OTP_PEPPER`, `OTP_MAX_ATTEMPTS`, `OTP_ALLOW_SELF_SIGNUP` (optional override: `WORSHIP_OTP_ALLOW_SELF_SIGNUP`). Outbound mail uses **Gmail SMTP** via `GMAIL_APP_PASSWORD` and `GMAIL_FROM` (see [`backend/src/mail.rs`](backend/src/mail.rs)); empty values are only workable if you never send mail.
- **OIDC (e.g. Google):** `OIDC_ISSUER_URL`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET`, `OIDC_REDIRECT_URL`, `OIDC_SCOPES`.
- **MCP OAuth:** `PUBLIC_BASE_URL` determines the OAuth issuer and protected resource URL at `{PUBLIC_BASE_URL}/mcp`. The local Vite setup uses `http://127.0.0.1:5173`. MCP is disabled in production until the HTTPS app origin is configured.
- **Database:** `DB_ADDRESS`, `DB_USERNAME`, `DB_PASSWORD`, `DB_MIGRATION_PATH`.
- **Demodata:** Set `DEMODATA=generic` for a deterministic local fixture with synthetic users, teams, 100 songs, collections, setlists, media, and likes. The fixture is applied on every backend startup while enabled, so changes to its deterministic records may be overwritten; it is rejected in production.

The generic fixture uses these synthetic accounts for ACL testing: `platform-admin@worshipviewer.test`, `team-admin@worshipviewer.test`, `maintainer@worshipviewer.test`, `guest@worshipviewer.test`, and `outsider@worshipviewer.test`. They remain separate from `INITIAL_ADMIN_USER_EMAIL`.

- **Static assets and uploads:** `STATIC_DIR`, `BLOB_DIR`, `PROFILE_PICTURE_DIR`, `BLOB_UPLOAD_MAX_BYTES`, `MEDIA_STAGING_DIR`, and persistent `MEDIA_FINAL_DIR`.
- **Sampler assets.** Set `AUDIO_SAMPLES_DIR` to the mounted sample pack. The default is `audio-samples` relative to the backend working directory. The pack contains `click/` and `pad/` samples and `cue/cues.cuebank`. For a container, add `--mount type=bind,src=/host/sample-pack,dst=/app/audio-samples,readonly -e AUDIO_SAMPLES_DIR=/app/audio-samples` to `docker run`. See the [audio samples contract](docs/business-logic-constraints/audio-samples.md) for the supported formats.
- **Rate limits:** `AUTH_RATE_LIMIT_RPS`, `AUTH_RATE_LIMIT_BURST`, `API_RATE_LIMIT_RPS`, `API_RATE_LIMIT_BURST`.
- **OpenAPI metadata:** `OPENAPI_CONTACT_EMAIL`, `OPENAPI_IMPRINT_URL`.

For authentication behavior (OTP, sessions, impersonation, and constraints), see [`docs/business-logic-constraints/authentication.md`](docs/business-logic-constraints/authentication.md) and [`docs/business-logic-constraints/impersonation.md`](docs/business-logic-constraints/impersonation.md).

The remote, read-only MCP integration and its OAuth setup are described in [`docs/mcp.md`](docs/mcp.md).

## Command-line interface (CLI)

You can talk to the Worship Viewer REST API from the terminal with the AI-oriented CLI `worshipviewer`. It uses the same API as the frontend and is easy to script.

### Installation

Prebuilt CLI archives for macOS ARM64 and x64, Windows x64, and Linux x64 are available in the app under **Install app → Other versions and platforms** and on the [GitHub releases page](https://github.com/xilefmusics/worshipviewer/releases). Extract the archive and place the `worshipviewer` binary (`worshipviewer.exe` on Windows) on your `PATH`.

To build the CLI from source, install a recent Rust toolchain (see [Install prerequisites](#install-prerequisites)) and run from the repository root:

```bash
cargo install --path cli
```

This installs a `worshipviewer` binary on your `$PATH`.

### Configuration

The CLI can use flags, environment variables, or a config file. Precedence:

1. CLI flags
2. Environment variables
3. Config file
4. Built-in defaults

- **Config file (optional)** — `~/.worshipviewer/config.toml`. On first use the CLI may **create** this file with defaults.
  ```toml
  base_url = "http://127.0.0.1:8080"
  sso_session = "admin"
  # Optional browser impersonation credential returned by `users impersonate`.
  # impersonation_cookie = "..."
  ```
- **Base URL** (backend address)
  - Flag: `--base-url`
  - Env: `WORSHIPVIEWER_BASE_URL`
  - Config: `base_url`
  - Default: `http://127.0.0.1:8080`
- **Authentication**
  - Cookie (typical for local dev): `--sso-session`, env `WORSHIPVIEWER_SSO_SESSION`, config `sso_session`. Sends `Cookie: sso_session=<value>` (backend cookie name is configurable; default matches).
  - Bearer: `--bearer-token`, env `WORSHIPVIEWER_BEARER_TOKEN` → `Authorization: Bearer …`.
  - Browser login: `worshipviewer auth login` opens the selected server in your default browser. Sign in if needed and approve the CLI request. The CLI caches a separate 12-hour bearer session in `~/.worshipviewer/credentials.json` (owner-only permissions on Unix); cached credentials are scoped to the selected base URL and used only when explicit credentials are absent.
  - Logout: `worshipviewer auth logout` revokes the session on the server and removes its cached credential. Run `worshipviewer auth login` again after the 12-hour session expires.
- **Timeout:** env `WORSHIPVIEWER_TIMEOUT_SECS`, flag `--timeout-secs`.
- **Output format:** global `--output auto|json|pretty|ndjson` or env **`WORSHIPVIEWER_OUTPUT`** (same values).

### Output and AI-friendly behavior

The CLI emits machine-readable JSON:

- Global flag: `--output auto|json|pretty|ndjson`
  - `auto` (default): pretty JSON in a TTY, compact when piped.
  - `json`: compact JSON.
  - `pretty`: human-readable.
  - `ndjson`: one JSON object per line (good for large lists).

For scripts and agents, prefer `--output json` or `--output ndjson`.

### Common commands

Inspect the API schema:

```bash
worshipviewer schema --output json
worshipviewer schema --path-prefix /api/v1/songs --output json
```

List and get songs:

```bash
worshipviewer songs list --output ndjson
worshipviewer songs get --id <song_id> --output json
```

Create or update with raw JSON:

```bash
worshipviewer songs create \
  --json '{"not_a_song":false,"blobs":[],"data":{...}}' \
  --output json
```

Dry-run a mutating request:

```bash
worshipviewer songs update \
  --id <song_id> \
  --json '{...}' \
  --dry-run \
  --output json
```

Manage uploaded media and shared rooms:

```bash
worshipviewer media list --is-background true --output ndjson
worshipviewer media upload --kind image --metadata '{"title":"Stage background"}' --file background.png
worshipviewer rooms create --json '{"team_id":"team_example","source_type":"setlist","source_id":"setlist_example"}'
worshipviewer rooms join room_id
# Copy connection_ticket and resume_credential from the join response.
worshipviewer rooms socket --connection-ticket "$ROOM_TICKET" \
  --room-id room_id --resume-credential "$ROOM_RESUME" --follow
```

`rooms socket` authenticates with the one-time ticket, fetches room history through the
authorized boundary, signals `history_ready`, then prints realtime events as JSON lines.
Use repeatable `--message '{"type":"change", ...}'` arguments to send room changes.

Start browser impersonation with cookie authentication:

```bash
worshipviewer users impersonate <user_id>
export WORSHIPVIEWER_IMPERSONATION_COOKIE='...'
worshipviewer auth impersonation-current
worshipviewer auth impersonation-stop
unset WORSHIPVIEWER_IMPERSONATION_COOKIE
```

Copy the printed `impersonation_cookie` value into the environment variable. The impersonation
cookie is kept separate from the primary `sso_session`; bearer-token auth does not activate
browser impersonation.

### Auth quickstart for local development

When you start the backend as shown in [Backend startup options](#backend-startup-options), you get an initial admin session with id `admin` and the `sso_session` cookie.

Example `~/.worshipviewer/config.toml`:

```toml
base_url = "http://127.0.0.1:8080"
sso_session = "admin"
```

Then:

```bash
worshipviewer songs list --output json
```

## Contribute

This app is from worshippers for worshippers. Contributions are welcome — coding can be worship too.

See [CONTRIBUTING.md](CONTRIBUTING.md) for PR checklists, OpenAPI regeneration, migration rules, and CI overview. Use `cargo fmt` and `cargo clippy` on the crates you touch; open issues and pull requests on [GitHub](https://github.com/xilefmusics/worshipviewer).

## License

[AGPL-3.0](LICENSE)
