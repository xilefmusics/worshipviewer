import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const browserSamplerMocks = vi.hoisted(() => ({
  constructor: vi.fn(),
  configure: vi.fn(),
  registerTrack: vi.fn(),
  append: vi.fn(),
  audio: { free: vi.fn() },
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
  setOutputRoutes: vi.fn(),
  startOutput: vi.fn(async () => {}),
  stateJson: vi.fn(() => JSON.stringify({ click: false, guide: false, pad: false, track: false })),
  toggle: vi.fn<(channel: string) => string>(() => JSON.stringify({ click: false, guide: true, pad: false, track: false })),
}))

vi.mock('@worshipviewer/chordlib-wasm', () => ({
  default: vi.fn().mockResolvedValue(undefined),
  TrackBuffer: class {
    append = browserSamplerMocks.append
    finish = () => browserSamplerMocks.audio
  },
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
    setOutputRoutes = browserSamplerMocks.setOutputRoutes
    startOutput = browserSamplerMocks.startOutput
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

  it('restores available pairs and changes routes on the playing sampler', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(Uint8Array.of(1, 2, 3))))
    vi.stubGlobal('AudioContext', class {
      destination = { maxChannelCount: 6 }
      close = vi.fn(async () => {})
    })
    vi.stubGlobal('localStorage', { getItem: () => JSON.stringify({ click: 2, guide: 4, track: 6, pad: 0 }) })
    const sampler = await import('./browser-sampler')
    const release = sampler.retainBrowserSampler()
    try {
      await sampler.prepareBrowserSampler()
      await sampler.toggleBrowserSampler('guide')
      expect(browserSamplerMocks.startOutput).toHaveBeenCalledWith(2, 4, 0, 0, '')
      await sampler.setBrowserOutputRoutes({ click: 0, guide: 2, track: 4, pad: 4, deviceId: 'usb' })
      expect(browserSamplerMocks.setOutputRoutes).toHaveBeenCalledWith(0, 2, 4, 4, 'usb')
    } finally {
      release()
    }
  })

  class Decoder {
    static instances: Decoder[] = []
    constructor() { Decoder.instances.push(this) }
    postMessage = vi.fn()
    terminate = vi.fn()
    onmessage!: (event: { data: Float32Array | string }) => void
  }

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

  it('prepares audio while click and pad run and reuses it on linked start', async () => {
    Decoder.instances = []
    vi.stubGlobal('Worker', Decoder)
    vi.stubGlobal('fetch', vi.fn(async () => new Response(Uint8Array.of(1, 2, 3))))
    const sampler = await import('./browser-sampler')
    const release = sampler.retainBrowserSampler()
    try {
      await sampler.prepareBrowserSampler()
      await sampler.toggleBrowserSampler('click')
      await sampler.toggleBrowserSampler('pad')
      const ready = vi.fn()
      const preparation = Promise.all([
        sampler.prepareBrowserSongTrack(config),
        sampler.prepareBrowserSongTrack(config),
      ]).then(ready)
      await vi.waitFor(() => expect(Decoder.instances).toHaveLength(1))
      expect(ready).not.toHaveBeenCalled()
      const pcm = new Float32Array(256 * 1024 + 2)
      Decoder.instances[0].onmessage({ data: pcm })
      await preparation
      expect(browserSamplerMocks.append).toHaveBeenCalledTimes(2)
      expect(Decoder.instances[0].terminate).toHaveBeenCalledOnce()
      await sampler.toggleBrowserSampler('linked', config)
      expect(Decoder.instances).toHaveLength(1)
      expect(browserSamplerMocks.append).toHaveBeenCalledTimes(2)
      expect(browserSamplerMocks.startOutput).toHaveBeenCalledOnce()
      expect(browserSamplerMocks.shutdown).not.toHaveBeenCalled()
      expect(browserSamplerMocks.toggle.mock.calls.map((call) => call[0])).toEqual(['click', 'pad', 'linked'])
    } finally {
      release()
    }
    await vi.waitFor(() => expect(browserSamplerMocks.audio.free).toHaveBeenCalledOnce())
  })

  it('cancels stale decodes and retries failed preparation', async () => {
    Decoder.instances = []
    vi.stubGlobal('Worker', Decoder)
    vi.stubGlobal('fetch', vi.fn(async () => new Response(Uint8Array.of(1, 2, 3))))
    const sampler = await import('./browser-sampler')
    const release = sampler.retainBrowserSampler()
    try {
      const first = sampler.prepareBrowserSongTrack(config)
      await vi.waitFor(() => expect(Decoder.instances).toHaveLength(1))
      const next = { ...config, songId: 'other' }
      const second = sampler.prepareBrowserSongTrack(next)
      await expect(first).rejects.toMatchObject({ name: 'AbortError' })
      expect(Decoder.instances[0].terminate).toHaveBeenCalledOnce()
      await vi.waitFor(() => expect(Decoder.instances).toHaveLength(2))
      Decoder.instances[1].onmessage({ data: 'decode failed' })
      await expect(second).rejects.toThrow('decode failed')
      const retry = sampler.prepareBrowserSongTrack(next)
      await vi.waitFor(() => expect(Decoder.instances).toHaveLength(3))
      Decoder.instances[2].onmessage({ data: Float32Array.of(0, 0) })
      await retry
    } finally {
      release()
    }
  })

  it('starts one linked audio timeline, queues a section and restarts with a fresh transport', async () => {
    vi.stubGlobal('Worker', class extends Decoder {
      postMessage = vi.fn(() => this.onmessage({ data: Float32Array.of(0, 0) }))
    })
    const bytes = Uint8Array.of(1, 2, 3)
    const fetch = vi.fn(async () => new Response(bytes))
    vi.stubGlobal('fetch', fetch)
    const sampler = await import('./browser-sampler')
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
        id, browserSamplerMocks.audio, 90, 2, 40, 2, 44100, JSON.stringify(config.sections), true,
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

  it('shares router startup and closes it if released while opening', async () => {
    const { prepareBrowserSampler, retainBrowserSampler, toggleBrowserSampler } = await import('./browser-sampler')
    const release = retainBrowserSampler()
    await prepareBrowserSampler()
    let finish!: () => void
    const startup = new Promise<void>((resolve) => { finish = resolve })
    browserSamplerMocks.startOutput.mockReturnValueOnce(startup)
    const first = toggleBrowserSampler('click')
    const second = toggleBrowserSampler('guide')
    expect(browserSamplerMocks.startOutput).toHaveBeenCalledTimes(1)
    release()
    finish()
    await expect(first).rejects.toThrow('stopped')
    await expect(second).rejects.toThrow('stopped')
    expect(browserSamplerMocks.shutdown).toHaveBeenCalledTimes(1)
    expect(browserSamplerMocks.free).toHaveBeenCalledTimes(1)
    expect(browserSamplerMocks.toggle).not.toHaveBeenCalled()
  })

  it('recovers after the browser rejects audio startup', async () => {
    const { prepareBrowserSampler, retainBrowserSampler, toggleBrowserSampler } = await import('./browser-sampler')
    const release = retainBrowserSampler()
    try {
      await prepareBrowserSampler()
      browserSamplerMocks.startOutput.mockRejectedValueOnce(new Error('Audio unavailable'))
      await expect(toggleBrowserSampler('guide')).rejects.toThrow('Audio unavailable')
      expect(browserSamplerMocks.free).toHaveBeenCalledTimes(1)
      await toggleBrowserSampler('guide')
      expect(browserSamplerMocks.startOutput).toHaveBeenCalledTimes(2)
    } finally {
      release()
    }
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
      expect(browserSamplerMocks.setPad).toHaveBeenCalledWith(1)
      expect(browserSamplerMocks.setPad).toHaveBeenCalledBefore(browserSamplerMocks.toggle)
    } finally {
      release()
    }
  })
})
