# Audio samples

- **BLC-AUD-001:** `GET /api/v1/audio-samples/{category}/{id}` requires an authenticated user and returns a fixed allowlisted click or pad sample from `AUDIO_SAMPLES_DIR`. The optional `format` query parameter defaults to `wav`; `format=mp3` is supported for pad samples.
- **BLC-AUD-002:** Supported categories are `click` and `pad`. Sample names are allowlisted; unknown names and path-like input return **404** and never resolve to arbitrary files.
- **BLC-AUD-003:** Click samples and pad samples requested as WAV are served as `audio/wav`. Pad samples requested as MP3 are served as `audio/mpeg`. Samples may be cached privately for one hour.
- **BLC-AUD-004:** `GET /api/v1/audio-samples/cue-bank` requires authentication and serves `cue/cues.cuebank` from the runtime sample directory as `application/octet-stream`. The sampler loads this file and registers its cues as one bank.
- **BLC-AUD-005:** Both endpoints return **404** when the requested file is absent. The backend can start without the sample directory. Desktop playback downloads the WAV and cue files on first use and caches them for offline playback.
