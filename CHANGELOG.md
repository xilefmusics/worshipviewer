# Changelog

All notable changes to Worship Viewer are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

- Add player click, guide, pad, and track playback controls with shared channel volumes, song tempo/meter/key adaptation, and authenticated sample downloads.
- Route media and player audio to separate stereo pairs on one 48 kHz interface. Changing the interface resets all outputs to channels 1–2.
- Decode backing tracks in a browser worker to keep playback responsive while loading songs.
- Serve sampler assets from the runtime `AUDIO_SAMPLES_DIR` mount and cache desktop downloads for offline playback.
- Fix desktop sampler startup for click, pad, and attached song tracks.
- Align backing tracks to the end of the guide count-in using their sample offsets.
- Restore full-bandwidth browser sampler playback.
- Add native media-library actions to save uploaded media files in the app's local data folder for offline playback and remove saved copies.
- Add desktop presentation controls for external displays and shareable windows, including OS-managed wireless extended displays.
- Use rounded corners for the native desktop app icon.
- Add browser-approved 12-hour Worship Viewer CLI sessions with local credential caching and logout revocation.
- Include songs with attached audio tracks in the media list and open them as standalone AV audio items.

### Added

- Show the total registered user count alongside usage trends in the admin metrics dashboard.
- Dedicated profile-picture storage and endpoints, with migration support for existing uploaded and OAuth pictures.
- Connected device management in account settings, including browser and operating-system details, session duration, and disconnect controls.
- Read-only remote MCP access to songs, setlists, and collections with OAuth consent, token rotation, and connected-app management.
- Setlist songs can save AV foreground and geometry settings alongside background overrides, with previews and explicit Save and Cancel controls. Room snapshots retain these settings.
- Native Tauri desktop apps for macOS, Windows, and Linux, with system-browser Google sign-in and release installers.
- A version-aware Install page with persistent server-cached installers, PWA installation, and links to older releases and other platforms.
- AV section shortcuts now jump to repeated or numbered occurrences with Shift and Alt variants.
- Ctrl+C copies the current player song as Worship Pro, and Ctrl+P opens its single-song PDF print preview.
- Import songs from searchable CCLI PDFs directly in song creation.
- Upload image backgrounds to the media library and use them in AV projection.
- Restore HTTP/1.1 backend transport for WebSocket handshakes and upload large media through bounded chunks.
- Add managed thumbnail uploads for video media and support looping video backgrounds and projected video previews in AV.
- Fixed-pool team Rooms with immutable captured song content, authenticated direct-link access, ordered shared messages, virtual vote ranking, and reconnecting presence.
- Rooms now share the AV controller's slide configuration with slide-only members, including line count, language, bilingual output, blank, and blackout state.
- Add AV foreground controls for lyric size, line count, alignment, text transform, and shadow.
- Add AV geometry overlays, including opacity, color and size controls and an inverted cross cutout.
- Add a sliced square AV overlay with two panels and one vertical cutout.
- Add a sliced rectangle AV overlay with four equal-width slices and three vertical cutouts.
- Spotify track and playlist Media items with external playback controls in the AV player.
- Independent grayscale text controls for primary and translated AV lyrics.
- `./scripts/verify-ci.sh` — one-shot local run of CI-equivalent checks (fmt, audit, tests, OpenAPI, frontend build).
- `backend/.cargo/audit.toml` — documents ignored transitive `rsa` advisory (no upstream fix).
- `pnpm audit` gate in frontend CI; `serialize-javascript` ≥7.0.5 via pnpm overrides.
- Cross-stack engineering docs: search contract, error UX taxonomy, offline/export security model, i18n locale policy, e2e coverage inventory, ops alerting guide.
- PDF export iframe DOM tests for `@page` / `@media print` CSS injection.
- Review prompt key-path fixes (`chordlib-wasm`, `setlist-broken-rows`, canonical OpenAPI path).
- Migration checksum-mismatch regression tests and multi-instance migration runner lock.
- Engineering docs hub (`docs/README.md`), ops runbooks, data-integrity guides, and `CONTRIBUTING.md`.

### Changed

- Keep click and pad controls in one scrollable row in the sheet player header. Choose a pad sound or tap the × beside the sliders to return to the main buttons. Choosing the current sound leaves playback untouched.
- Simplify About page metadata by removing its duplicated tagline and frontend build timestamp, and show the browser alongside the web platform.
- AV output opens automatically by default, with settings for the preferred desktop display or shareable window; settings navigation now includes Audio and MIDI tabs.
- Team names and slide deck titles are now edited in their respective editor fields instead of the headbar.
- Media library rows now show image previews, the first slide of decks, or a generic placeholder, and their actions use the shared hub drawer.
- Right-clicking a song, setlist, collection, room, or Admin Users row/card now opens its actions drawer.
- Ray is now the only built-in AV background and is labeled Default.
- Rendered sheets and PDF exports now honor capo shape settings.
- Sheet players now use native browser snapping through songs. Mobile standalone players open their TOC and header with a middle tap and close them with a left swipe.
- Player chord sections now render in a background worker with cached results, and the table of contents dismisses with a smoother animation.
- Demodata fixtures are reapplied on every backend startup when `DEMODATA=generic` is enabled; the seed marker table has been removed.
- Room playback and votes now replay from ordered messages over an immutable song pool. A local opt-in diagnostic viewer exports the bounded replay/live message log without credentials.
- Admin Users and Metrics now use the same hub chrome as collections and songs: a bottom tab bar with Leave, hub-style user rows, and the shared right-hand actions drawer. Impersonation starts immediately from that drawer.
- `openapi-sync.mjs` resolves canonical OpenAPI from repo root (`docs/openapi.json`).
- Backend CI `cargo audit` runs per-crate (`cd … && cargo audit`) — compatible with cargo-audit 0.22+.
- OpenAPI Problem type documentation references [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457) (successor to RFC 7807).

### Fixed

- Resolve the vulnerable `cross-spawn` version used by frontend lint tooling.
- Keep ChatGPT MCP authorization URLs with query parameters out of the PWA navigation fallback so they reach the OAuth server.
- New AV controllers open on the configured background without restoring prior projected content or playback.
- Retry shared AV background changes after a Room connection reconnects.
- Translated player chord sheets no longer show unmatched primary-language text or a generated hyphen before the first translated chord (chordlib 0.18.2).
- Room settings back navigation now returns to the same room and display mode.
- Mobile player TOCs now scroll through their final entries below the fullscreen header.
- Markdown rendering now uses the corrected `chordlib` 0.17.0 implementation.
- Songs can no longer be linked to multiple collections, including during concurrent writes. Duplicating a collection now creates an empty copy with its title, owner, and cover.
- Song editor key changes now preserve the selected transpose-or-keep chord behavior when autosaving.
- Dark and light AV lyrics remain visible over checkerboard slide-selector previews.
- Unliked songs disappear immediately from the sheet player's Liked table of contents and show inverse heart feedback.

## Release process

1. Move `[Unreleased]` items into a dated version section (`## [x.y.z] - YYYY-MM-DD`).
2. Tag the release in Git with a plain semantic version (`git tag X.Y.Z`).
3. Docker images for `main` and tags are published by [Backend CI](.github/workflows/backend-ci.yml); the [Desktop release workflow](.github/workflows/desktop-release.yml) builds platform installers for version tags.

Until automated releases exist, version numbers track the backend crate (`backend/Cargo.toml`) and OpenAPI `info.version`.
