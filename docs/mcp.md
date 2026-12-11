# Remote MCP integration

Worship Viewer exposes a remote MCP server at `POST /mcp`. It uses the Rust MCP SDK's stateless Streamable HTTP transport and supports protocol revisions `2025-03-26`, `2025-06-18`, `2025-11-25`, and `2026-07-28`.

## OAuth setup

Set `PUBLIC_BASE_URL` to the public app origin. In production MCP is disabled when the default local origin is left unchanged; setting an HTTPS app origin enables it. For the local Vite setup, use `http://127.0.0.1:5173`; Vite proxies OAuth discovery, token, revocation, and MCP requests to the backend while serving the consent screen itself. The resource identifier is exactly `{PUBLIC_BASE_URL}/mcp`.

The server publishes:

- Authorization server metadata at `/.well-known/oauth-authorization-server`.
- Protected resource metadata at `/.well-known/oauth-protected-resource` and `/.well-known/oauth-protected-resource/mcp`.
- Authorization code, token, and revocation endpoints under `/oauth`.
- Consent and connected-grant endpoints under `/api/v1/mcp/oauth`.

The OAuth server supports ChatGPT's stable CIMD client ID (`https://chatgpt.com/oauth/client.json`), the authorization-code grant, PKCE with `S256`, resource indicators, `music:read` and `music:write` scopes, and refresh-token rotation. Read-only clients request `music:read`; clients that can edit request both scopes. Existing read-only grants remain valid. Reuse of a rotated refresh token revokes its grant family. The redirect URI must exactly match the metadata document and use HTTPS. Other CIMD clients are not supported. No OpenID Connect identity claims are issued.

Users sign in through Worship Viewer's existing Google OIDC or email OTP login and review the requested access on the consent screen. Access tokens last 15 minutes. Rotating refresh tokens have a 30-day absolute lifetime. Connected apps can be disconnected from **Settings → Connections**.

## Available tools

| Tool | Input | Result |
| --- | --- | --- |
| `ultimate_guitar_html_to_worship_pro` | `source` (Ultimate Guitar HTML string) | Parsed song as Worship Pro text; invalid or unsupported HTML returns a parser error. Requires only `music:read` and does not modify database records. |
| `format_worship_pro` | `source` (Worship Pro string) | Canonically formatted Worship Pro string; invalid input returns a parser error. Requires only `music:read` and does not modify database records. |
| `search_songs` | Optional `q`, `team`, `lang`, `tag`, `sort`, `page`, `page_size` | Matching songs and total count |
| `get_song` | `id` | One song |
| `search_setlists` | Optional `q`, `team`, `page`, `page_size` | Matching setlists and total count |
| `get_setlist` | `id` | One setlist |
| `search_collections` | Optional `q`, `team`, `page`, `page_size` | Matching collections and total count |
| `get_collection` | `id` | One collection |
| `get_setlist_songs` | `id`, optional `page`, `page_size` | Full songs in setlist order and total count |
| `get_collection_songs` | `id`, optional `page`, `page_size` | Full songs in collection order and total count |
| `list_my_teams` | None | Team ids, names, personal-team flag, and the caller's access role; member emails are omitted |
| `create_song` | `collection_id`, `chordpro` | Created song; appends it to the required collection |
| `update_song` | `id` plus exactly one of `chordpro` or `metadata` | Updated song; ChordPro replaces song content, metadata patches selected fields |
| `create_setlist` | `title`, ordered `song_ids`, optional `owner` | Created setlist |
| `update_setlist` | `id`, optional `title` and/or ordered `song_ids` | Updated setlist; media slots are retained |
| `create_collection` | `title`, optional `song_ids` and `owner` | Created collection |
| `update_collection` | `id`, optional `title`, `add_song_ids` | Updated collection; existing song links are retained |
| `transfer_song_between_collections` | Source collection, song, target collection, optional `nr` | Source and target after the atomic transfer |

Search page size defaults to 20 and is capped at 100. Nested song reads use the same bounds. The tools call the same per-user service methods as the REST API. Team filters do not grant additional visibility. Collection edits retain existing links; moving a song between collections uses the atomic transfer tool. The endpoint does not expose delete, media, session, or administrative tools.

## Protocol and security notes

- Bearer tokens are opaque. The database stores hashes rather than token values.
- A tool call reloads the user's current authorization context, so team membership changes apply without waiting for the access token to expire.
- Every write tool requires an OAuth grant containing `music:write` and the user's existing library edit access for the target resource. `music:read` grants can still use every read tool.
- Song creation requires a writable collection. Setlist and collection creation may target a writable team; omitted `owner` uses the user's personal team.
- OAuth consent actions require the browser `Origin` to match the configured app origin or the request origin used by the same-origin frontend.
- OAuth and MCP routes use the configured auth/API IP rate limits.
- MCP OAuth state and grants are stored in the application's SurrealDB database. Apply the standard backend database backup and retention policies.

See [authentication BLCs](business-logic-constraints/authentication.md#mcp-oauth) for the machine-checkable behavior contract.
