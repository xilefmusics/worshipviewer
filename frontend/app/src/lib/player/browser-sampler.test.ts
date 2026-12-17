import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const browserSamplerMocks = vi.hoisted(() => ({
  constructor: vi.fn(),
  configure: vi.fn(),
  registerTrack: vi.fn(),
  jumpToSection: vi.fn(),
  free: vi.fn(),
  registerPad: vi.fn(),
  setClickMode: vi.fn(),
  setMix: vi.fn(),
  setPad: vi.fn(),
  setPadAttack: vi.fn(),
  setPadBrightness: vi.fn(),
  setPadRelease: vi.fn(),
  shutdown: vi.fn(),
  stateJson: vi.fn(() => JSON.stringify({ click: false, guide: false, pad: false, track: false })),
  toggle: vi.fn(() => JSON.stringify({ click: false, guide: true, pad: false, track: false })),
}))

vi.mock('@worshipviewer/chordlib-wasm', () => ({
  default: vi.fn().mockResolvedValue(undefined),
  BrowserSampler: class {
    constructor(...args: unknown[]) {
      browserSamplerMocks.constructor(...args)
    }
    configure = browserSamplerMocks.configure
    registerTrack = browserSamplerMocks.registerTrack
    jumpToSection = browserSamplerMocks.jumpToSection
    free = browserSamplerMocks.free
    registerPad = browserSamplerMocks.registerPad
    setClickMode = browserSamplerMocks.setClickMode
    setMix = browserSamplerMocks.setMix
    setPad = browserSamplerMocks.setPad
    setPadAttack = browserSamplerMocks.setPadAttack
    setPadBrightness = browserSamplerMocks.setPadBrightness
    setPadRelease = browserSamplerMocks.setPadRelease
    shutdown = browserSamplerMocks.shutdown
    stateJson = browserSamplerMocks.stateJson
    toggle = browserSamplerMocks.toggle
  },
}))

describe('browser sampler cue bank loading', () => {
  beforeEach(() => {
    vi.resetModules()
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    vi.clearAllMocks()
  })

  it('fetches the cue bank once and passes it to the sampler', async () => {
    const requestedUrls: string[] = []
    const sampleBytes = Uint8Array.of(0x43, 0x55, 0x45, 0x42, 1, 2, 3).buffer
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input)
      requestedUrls.push(url)
      const retryCueBank = url.endsWith('/cue-bank')
        && requestedUrls.filter((requestedUrl) => requestedUrl === url).length === 1
      return {
        ok: !retryCueBank,
        status: retryCueBank ? 429 : 200,
        headers: {
          get: (name: string) => {
            if (name === 'retry-after') return retryCueBank ? '0' : null
            if (name !== 'content-type') return null
            if (url.endsWith('/cue-bank')) return 'application/octet-stream'
            return url.includes('format=mp3') ? 'audio/mpeg' : 'audio/wav'
          },
        },
        arrayBuffer: async () => sampleBytes,
      } as unknown as Response
    }))

    const {
      prepareBrowserSampler,
      retainBrowserSampler,
      toggleBrowserSampler,
    } = await import('./browser-sampler')

    const release = retainBrowserSampler()
    try {
      await prepareBrowserSampler()
      await toggleBrowserSampler('guide')

      expect(requestedUrls).toContain('/api/v1/audio-samples/cue-bank')
      expect(requestedUrls).toContain('/api/v1/audio-samples/pad/warm?format=mp3&v=1')
      expect(requestedUrls.filter((url) => url.endsWith('/cue-bank'))).toHaveLength(2)
      expect(requestedUrls.some((url) => /cue-(bundle|manifest)/.test(url))).toBe(false)
      expect(requestedUrls.some((url) => /\/audio-samples\/cue\//.test(url))).toBe(false)
      expect(browserSamplerMocks.constructor).toHaveBeenCalledTimes(1)
      expect(browserSamplerMocks.constructor.mock.calls[0]).toHaveLength(4)
      expect(browserSamplerMocks.constructor.mock.calls[0][3]).toEqual(
        Uint8Array.from([0x43, 0x55, 0x45, 0x42, 1, 2, 3]),
      )
    } finally {
      release()
    }
  })

  it('starts one linked audio timeline, queues a section and restarts with a fresh transport', async () => {
    const bytes = Uint8Array.of(1, 2, 3)
    const fetch = vi.fn(async () => new Response(bytes))
    vi.stubGlobal('fetch', fetch)
    const sampler = await import('./browser-sampler')
    const config = {
      songId: 'song-1',
      track: {
        id: 'track-1', format: 'mp3' as const, offset_samples: 40, first_section_offset_beats: 2,
        sample_rate_hz: 44100, byte_length: 3,
      },
      bpm: 90, sourceKeyLevel: 2, firstSectionOffsetBeats: 2,
      sections: [{ name: 'Intro', bars: 2 }, { name: 'Verse', bars: 4 }],
      sectionCountInBeforeStart: true,
    }
    const playing = JSON.stringify({ guide: true, track: true })
    browserSamplerMocks.toggle.mockReturnValueOnce(playing).mockReturnValueOnce(playing)
    const release = sampler.retainBrowserSampler()
    try {
      await sampler.prepareBrowserSampler()
      await sampler.prepareBrowserSongTrack(config)
      await sampler.toggleBrowserSampler('linked', config)
      const id = browserSamplerMocks.registerTrack.mock.calls[0][0]
      expect(browserSamplerMocks.registerTrack).toHaveBeenCalledTimes(1)
      expect(browserSamplerMocks.registerTrack).toHaveBeenCalledWith(
        id, bytes, 90, 2, 40, 2, 44100, JSON.stringify(config.sections), true,
      )
      expect(browserSamplerMocks.toggle).toHaveBeenCalledExactlyOnceWith('linked', id)
      sampler.jumpBrowserSamplerToSection(1)
      expect(browserSamplerMocks.jumpToSection).toHaveBeenCalledExactlyOnceWith(1)
      browserSamplerMocks.stateJson.mockReturnValueOnce(playing)
      expect(await sampler.toggleBrowserSampler('linked', config)).toMatchObject({
        guide: false, track: false, trackSectionIndex: null,
      })
      expect(browserSamplerMocks.shutdown).toHaveBeenCalledTimes(1)
      await sampler.toggleBrowserSampler('linked', config)
      expect(browserSamplerMocks.constructor).toHaveBeenCalledTimes(2)
      expect(browserSamplerMocks.toggle).toHaveBeenLastCalledWith('linked', id)
      expect(fetch).toHaveBeenCalledTimes(5)
    } finally {
      release()
    }
  })

  it('rejects a WAV response for an MP3 pad request', async () => {
    const requestedUrls: string[] = []
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input)
      requestedUrls.push(url)
      return {
        ok: true,
        status: 200,
        headers: {
          get: (name: string) => {
            if (name !== 'content-type') return null
            if (url.includes('/pad/warm?format=mp3&v=1')) return 'audio/wav'
            if (url.includes('format=mp3')) return 'audio/mpeg'
            if (url.endsWith('/cue-bank')) return 'application/octet-stream'
            return 'audio/wav'
          },
        },
        arrayBuffer: async () => new ArrayBuffer(8),
      } as unknown as Response
    }))

    const { prepareBrowserSampler } = await import('./browser-sampler')

    await expect(prepareBrowserSampler()).rejects.toThrow(
      'Pad sample response has content type audio/wav; expected audio/mpeg',
    )
    expect(requestedUrls).toContain('/api/v1/audio-samples/pad/warm?format=mp3&v=1')
  })
})

describe('browser sampler playback activation', () => {
  beforeEach(() => {
    vi.resetModules()
    vi.stubGlobal('fetch', vi.fn(async () => new Response(Uint8Array.of(1, 2, 3))))
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    vi.clearAllMocks()
  })

  it('creates the audio output during the first playback call after preloading the default pad', async () => {
    const audioSession = { type: 'auto' }
    vi.stubGlobal('navigator', { audioSession })
    const {
      prepareBrowserSampler,
      retainBrowserSampler,
      setBrowserSamplerPad,
      toggleBrowserSampler,
    } = await import('./browser-sampler')

    const release = retainBrowserSampler()
    try {
      await prepareBrowserSampler()
      await setBrowserSamplerPad(0)
      expect(browserSamplerMocks.constructor).not.toHaveBeenCalled()
      expect(audioSession.type).toBe('auto')

      const playback = toggleBrowserSampler('guide')
      expect(audioSession.type).toBe('playback')
      expect(browserSamplerMocks.constructor).toHaveBeenCalledTimes(1)
      expect(await playback).toMatchObject({ guide: true })
    } finally {
      release()
    }
    expect(audioSession.type).toBe('auto')
  })

  it('registers the preloaded pad before its first playback', async () => {
    const {
      prepareBrowserSampler,
      retainBrowserSampler,
      setBrowserSamplerPad,
      toggleBrowserSampler,
    } = await import('./browser-sampler')

    const release = retainBrowserSampler()
    try {
      await prepareBrowserSampler()
      await setBrowserSamplerPad(1)
      expect(browserSamplerMocks.constructor).not.toHaveBeenCalled()
      expect(browserSamplerMocks.registerPad).not.toHaveBeenCalled()
      expect(fetch).toHaveBeenCalledTimes(5)

      const playback = toggleBrowserSampler('pad')
      expect(browserSamplerMocks.constructor).toHaveBeenCalledTimes(1)
      await playback

      expect(fetch).toHaveBeenCalledTimes(5)
      expect(browserSamplerMocks.registerPad).toHaveBeenCalledWith(1, Uint8Array.of(1, 2, 3))
      expect(browserSamplerMocks.setPad).toHaveBeenCalledWith(1, 0)
      expect(browserSamplerMocks.setPad).toHaveBeenCalledBefore(browserSamplerMocks.toggle)
    } finally {
      release()
    }
  })
})
