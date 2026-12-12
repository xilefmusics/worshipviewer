import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const browserSamplerMocks = vi.hoisted(() => ({
  constructor: vi.fn(),
  configure: vi.fn(),
  free: vi.fn(),
  setClickMode: vi.fn(),
  setMix: vi.fn(),
  setPadBrightness: vi.fn(),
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
    free = browserSamplerMocks.free
    setClickMode = browserSamplerMocks.setClickMode
    setMix = browserSamplerMocks.setMix
    setPadBrightness = browserSamplerMocks.setPadBrightness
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
