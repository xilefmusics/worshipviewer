import { prepareTrackAudio } from './song-track-decoder'
import { supportsBrowserOutputs } from '@/lib/player/browser-audio-devices'
import { browserChannelCount, readSampleOutputRoutes, type SampleChannels } from '@/lib/player/audio-sample-output-routes'
import type { SongTrack } from '@/api/song-tracks'
import { songTrackDataUrl } from '@/api/media-upload'
import { PAD_PRESET_IDS, type ClickMode } from '@/lib/player/audio-sample-settings'
import type { SamplerTrackSection } from '@/lib/player/song-track-sections'

export type SamplerChannel =
  | 'click'
  | 'guide'
  | 'guide_section'
  | 'pad'
  | 'track'
  | 'linked'
  | 'track_silent'
export type BrowserPlaybackSnapshot = Record<'click' | 'guide' | 'pad' | 'track', boolean> & {
  trackSectionIndex?: number | null
}

type BrowserSamplerModule = typeof import('@worshipviewer/chordlib-wasm')
type BrowserSampler = InstanceType<BrowserSamplerModule['BrowserSampler']>
type SamplePackBytes = [
  clickHard: Uint8Array,
  clickSoft: Uint8Array,
]
type SongConfig = {
  songId: string
  bpm: number
  numerator: number
  denominator: number
  keyLevel: number
  sections: SamplerTrackSection[]
}

export type BrowserSongTrackConfig = {
  songId: string
  track: SongTrack
  bpm: number
  sourceKeyLevel: number
  firstSectionOffsetBeats: number
  sections: SamplerTrackSection[]
  sectionCountInBeforeStart: boolean
}

const emptyPlayback: BrowserPlaybackSnapshot = {
  click: false,
  guide: false,
  pad: false,
  track: false,
  trackSectionIndex: null,
}
const DEFAULT_MIX = { click: 0.8, guide: 0.8, pad: 0.35, track: 0.8 }
const MP3_SAMPLE_CACHE_VERSION = 1
let wasmPromise: Promise<BrowserSamplerModule> | null = null
let warmPadPromise: Promise<Uint8Array> | null = null
let cueBankPromise: Promise<Uint8Array> | null = null
let samplePackPromise: Promise<SamplePackBytes> | null = null
let wasm: BrowserSamplerModule | null = null
let warmPadBytes: Uint8Array | null = null
let cueBankBytes: Uint8Array | null = null
let samplePackBytes: SamplePackBytes | null = null
let sampler: BrowserSampler | null = null
let restoreAudioSession: (() => void) | undefined
let starting: Promise<BrowserSampler> | null = null
let consumers = 0
let trackGeneration = 0
let sectionEventFrame: number | null = null
const sectionListeners = new Set<(sectionIndex: number | null) => void>()
let songConfig: SongConfig = {
  songId: '',
  bpm: 120,
  numerator: 4,
  denominator: 4,
  keyLevel: 0,
  sections: [],
}
let mix = { ...DEFAULT_MIX }
let selectedPadIndex = 0
let padBrightness = 1
let padAttack = 5039
let padRelease = 5039
let clickMode: ClickMode = 'weighted'
const registeredPads = new Set<number>([0])
const padSampleLoads = new Map<number, Promise<Uint8Array>>()
const audioSampleLoads = new Map<string, Promise<Uint8Array>>()
const trackBytes = new Map<string, Promise<ArrayBuffer>>()
let preparedTrack: {
  key: string
  controller: AbortController
  audio: ReturnType<typeof prepareTrackAudio>
} | null = null
const registeredTracks = new Set<string>()

export async function setBrowserOutputRoutes({ click, guide, track, pad, deviceId }: SampleChannels & { deviceId?: string | null }): Promise<void> {
  const instance = sampler ?? await starting
  await instance?.setOutputRoutes(click, guide, track, pad, deviceId ?? '')
}

export function retainBrowserSampler(): () => void {
  consumers += 1
  return () => {
    consumers = Math.max(0, consumers - 1)
    if (consumers !== 0) return
    disposeSampler()
    clearPreparedTrack()
    trackBytes.clear()
  }
}

function disposeSampler(): void {
  if (starting) {
    starting = null
    restoreAudioSession?.()
    restoreAudioSession = undefined
  }
  if (!sampler) return
  const current = sampler
  sampler = null
  stopSectionEventLoop()
  try {
    current.shutdown()
  } finally {
    current.free()
    restoreAudioSession?.()
    restoreAudioSession = undefined
    registeredPads.clear()
    registeredPads.add(0)
    registeredTracks.clear()
  }
}

export async function prepareBrowserSampler(): Promise<void> {
  const [module, pad, bank, pack] = await Promise.all([
    loadWasm(), loadWarmPad(), loadCueBank(), loadSamplePack(),
  ])
  wasm = module
  warmPadBytes = pad
  cueBankBytes = bank
  samplePackBytes = pack
}

export function configureBrowserSampler(config: SongConfig): void {
  songConfig = config
  if (sampler) applySamplerConfig(sampler)
}

export async function playBrowserSamplerTrackWithKeyAndBpm(
  config: BrowserSongTrackConfig,
  audible: boolean,
  nextSong: SongConfig,
): Promise<BrowserPlaybackSnapshot> {
  const instance = await ensureSampler()
  const id = samplerTrackId(config)
  const generation = trackGeneration
  await registerTrack(instance, config, id)
  if (generation !== trackGeneration || sampler !== instance) throw new Error('Browser sampler was stopped')
  const snapshot = parsePlayback(instance.playTrackWithKeyAndBpm(
    id,
    nextSong.bpm,
    nextSong.numerator,
    nextSong.denominator,
    nextSong.keyLevel,
    audible,
    nextSong.songId,
    JSON.stringify(nextSong.sections),
  ))
  songConfig = nextSong
  return snapshot
}

export function setBrowserSamplerMix(nextMix: typeof DEFAULT_MIX): void {
  mix = {
    click: sanitizeVolume(nextMix.click, DEFAULT_MIX.click),
    guide: sanitizeVolume(nextMix.guide, DEFAULT_MIX.guide),
    pad: sanitizeVolume(nextMix.pad, DEFAULT_MIX.pad),
    track: sanitizeVolume(nextMix.track, DEFAULT_MIX.track),
  }
  if (sampler) applySamplerMix(sampler)
}

export async function setBrowserSamplerPad(index: number): Promise<void> {
  const safeIndex = Math.max(0, Math.min(PAD_PRESET_IDS.length - 1, Math.trunc(index)))
  selectedPadIndex = safeIndex
  if (!wasm || !warmPadBytes) {
    return
  }
  const bytes = registeredPads.has(safeIndex) ? null : await loadPadSample(safeIndex)
  const instance = sampler
  if (!instance || selectedPadIndex !== safeIndex) return
  if (bytes && !registeredPads.has(safeIndex)) {
    instance.registerPad(safeIndex, bytes)
    registeredPads.add(safeIndex)
  }
  instance.setPad(safeIndex)
}

export function setBrowserSamplerPadBrightness(brightness: number): void {
  padBrightness = sanitizeVolume(brightness, 1)
  if (sampler) sampler.setPadBrightness(padBrightness)
}

export function setBrowserSamplerPadAttack(milliseconds: number): void {
  padAttack = sanitizeEnvelope(milliseconds, 5039)
  if (sampler) sampler.setPadAttack(padAttack)
}

export function setBrowserSamplerPadRelease(milliseconds: number): void {
  padRelease = sanitizeEnvelope(milliseconds, 5039)
  if (sampler) sampler.setPadRelease(padRelease)
}

export function setBrowserSamplerClickMode(mode: ClickMode): void {
  clickMode = mode
  if (sampler) sampler.setClickMode(clickMode)
}

function clearPreparedTrack(): void {
  if (!preparedTrack) return
  preparedTrack.controller.abort()
  void preparedTrack.audio.then((track) => track.free(), () => {})
  preparedTrack = null
}

function downloadTrack(config: BrowserSongTrackConfig, key: string): Promise<ArrayBuffer> {
  const existing = trackBytes.get(key)
  if (existing) return existing
  const request = fetch(songTrackDataUrl(config.songId), { credentials: 'include' }).then((response) => {
    if (!response.ok) throw new Error(`Song track request failed (${response.status})`)
    return response.arrayBuffer()
  }).catch((error: unknown) => {
    if (trackBytes.get(key) === request) trackBytes.delete(key)
    throw error
  })
  trackBytes.set(key, request)
  return request
}

function prepareTrack(config: BrowserSongTrackConfig) {
  const key = trackAudioKey(config)
  if (preparedTrack?.key === key) return preparedTrack
  clearPreparedTrack()
  const controller = new AbortController()
  const audio = Promise.all([downloadTrack(config, key), loadWasm()])
    .then(([bytes, module]) => prepareTrackAudio(bytes, module.TrackBuffer, controller.signal))
    .catch((error: unknown) => {
      if (preparedTrack?.controller === controller) preparedTrack = null
      throw error
    })
  preparedTrack = { key, controller, audio }
  return preparedTrack
}

export async function prepareBrowserSongTrack(config: BrowserSongTrackConfig): Promise<void> {
  await prepareTrack(config).audio
}

export async function toggleBrowserSampler(
  channel: SamplerChannel,
  trackConfig?: BrowserSongTrackConfig,
): Promise<BrowserPlaybackSnapshot> {
  const instance = await ensureSampler()
  if (
    channel === 'pad' &&
    !registeredPads.has(selectedPadIndex) &&
    !parsePlayback(instance.stateJson()).pad
  ) {
    await setBrowserSamplerPad(selectedPadIndex)
    if (sampler !== instance) throw new Error('Browser sampler was stopped')
  }
  const trackId = trackConfig ? samplerTrackId(trackConfig) : ''

  if (channel === 'linked') {
    const current = parsePlayback(instance.stateJson())
    if (current.track && current.guide) return stopTrack(current)
    if (!trackConfig) throw new Error('No song track is loaded')
    return registerAndStartTrack(instance, trackConfig, trackId, channel)
  }
  const isTrackChannel = channel === 'track' || channel === 'track_silent'
  if (!isTrackChannel || parsePlayback(instance.stateJson()).track) {
    return parsePlayback(instance.toggle(channel, trackId))
  }
  if (!trackConfig) throw new Error('No song track is loaded')

  return registerAndStartTrack(instance, trackConfig, trackId, channel)
}

export function stopBrowserSamplerTrack(): BrowserPlaybackSnapshot {
  return stopTrack(getBrowserSamplerPlayback())
}

function stopTrack(current: BrowserPlaybackSnapshot): BrowserPlaybackSnapshot {
  trackGeneration += 1
  if (!sampler) {
    disposeSampler()
    return emptyPlayback
  }
  if (!current.track && !current.guide) return current
  // Pausing preserves the current beat and pending jumps. Drop the idle transport
  // so a new start gets a fresh downbeat, retaining the downloaded assets.
  if (!current.click && !current.pad) {
    disposeSampler()
    return emptyPlayback
  }
  if (current.guide) sampler.toggle('guide', '')
  return parsePlayback(sampler.stopTrack())
}

export function jumpBrowserSamplerToSection(index: number): void {
  if (!Number.isSafeInteger(index) || index < 0) {
    throw new Error('Invalid song track section index')
  }
  if (!sampler) throw new Error('Browser sampler is not playing')
  sampler.jumpToSection(index)
}

export function getBrowserSamplerPlayback(): BrowserPlaybackSnapshot {
  if (!sampler) return emptyPlayback
  try {
    return parsePlayback(sampler.stateJson())
  } catch {
    return emptyPlayback
  }
}

export function subscribeBrowserSamplerSections(
  listener: (sectionIndex: number | null) => void,
): () => void {
  sectionListeners.add(listener)
  if (sampler) {
    try {
      listener(parsePlayback(sampler.stateJson()).trackSectionIndex ?? null)
    } catch {
      listener(null)
    }
  }
  ensureSectionEventLoop()
  return () => {
    sectionListeners.delete(listener)
    if (sectionListeners.size === 0) stopSectionEventLoop()
  }
}

async function registerAndStartTrack(
  instance: BrowserSampler,
  config: BrowserSongTrackConfig,
  id: string,
  channel: 'track' | 'track_silent' | 'linked',
): Promise<BrowserPlaybackSnapshot> {
  const generation = trackGeneration
  await registerTrack(instance, config, id)
  if (generation !== trackGeneration || sampler !== instance) throw new Error('Browser sampler was stopped')
  return parsePlayback(instance.toggle(channel, id))
}

async function registerTrack(
  instance: BrowserSampler,
  config: BrowserSongTrackConfig,
  id: string,
): Promise<void> {
  if (!registeredTracks.has(id)) {
    const generation = trackGeneration
    const pending = prepareTrack(config)
    const audio = await pending.audio
    pending.controller.signal.throwIfAborted()
    if (registeredTracks.has(id)) return
    if (generation !== trackGeneration || sampler !== instance) throw new Error('Browser sampler was stopped')
    instance.registerTrack(
      id,
      audio,
      config.bpm,
      config.sourceKeyLevel,
      config.track.offset_samples,
      config.firstSectionOffsetBeats,
      config.track.sample_rate_hz,
      JSON.stringify(config.sections),
      config.sectionCountInBeforeStart,
    )
    registeredTracks.add(id)
  }
}

async function ensureSampler(): Promise<BrowserSampler> {
  if (sampler) return sampler
  if (starting) return starting
  if (!wasm || !warmPadBytes || !samplePackBytes || !cueBankBytes) {
    throw new Error('Browser sampler is still loading')
  }
  restoreAudioSession = startPlaybackAudioSession()
  let instance: BrowserSampler
  try {
    instance = new wasm.BrowserSampler(warmPadBytes, ...samplePackBytes, cueBankBytes)
  } catch (error) {
    restoreAudioSession?.()
    restoreAudioSession = undefined
    throw error
  }
  // Start the Web Audio router from the gesture and publish only a ready instance.
  const { click, guide, track, pad, deviceId } = readSampleOutputRoutes(true)
  const sink = deviceId && supportsBrowserOutputs() ? deviceId : ''
  const limit = sink ? 32 : click || guide || track || pad ? browserChannelCount() : 2
  const pair = (start: number) => start + 2 <= limit ? start : 0
  const pending = instance.startOutput(pair(click), pair(guide), pair(track), pair(pad), sink).then(() => {
    if (starting !== pending) throw new Error('Browser sampler was stopped')
    applySamplerConfig(instance)
    applySamplerMix(instance)
    instance.setClickMode(clickMode)
    instance.setPadBrightness(padBrightness)
    instance.setPadAttack(padAttack)
    instance.setPadRelease(padRelease)
    starting = null
    sampler = instance
    if (selectedPadIndex !== 0) void setBrowserSamplerPad(selectedPadIndex).catch(() => {})
    ensureSectionEventLoop()
    return instance
  }).catch((error: unknown) => {
    if (starting === pending) disposeSampler()
    instance.shutdown()
    instance.free()
    throw error
  })
  starting = pending
  return pending
}

function startPlaybackAudioSession(): (() => void) | undefined {
  const { audioSession } = navigator as Navigator & { audioSession?: { type: string } }
  if (!audioSession || audioSession.type === 'playback') return
  const previousType = audioSession.type
  // iOS can silence the default Web Audio session when the device is in Silent Mode.
  audioSession.type = 'playback'
  return () => {
    if (audioSession.type === 'playback') audioSession.type = previousType
  }
}

function ensureSectionEventLoop(): void {
  if (sectionEventFrame !== null || !sampler || sectionListeners.size === 0) return
  let previous: number | null | undefined
  const poll = () => {
    sectionEventFrame = null
    const instance = sampler
    if (!instance || sectionListeners.size === 0) return
    try {
      const index = instance.sectionIndex() ?? null
      if (index !== previous) {
        previous = index
        for (const listener of sectionListeners) listener(index)
      }
    } catch {
      // The next animation frame can recover after a transient event read failure.
    }
    if (sampler && sectionListeners.size > 0) {
      sectionEventFrame = window.requestAnimationFrame(poll)
    }
  }
  sectionEventFrame = window.requestAnimationFrame(poll)
}

function stopSectionEventLoop(): void {
  if (sectionEventFrame !== null) {
    window.cancelAnimationFrame(sectionEventFrame)
    sectionEventFrame = null
  }
}

function applySamplerConfig(instance: BrowserSampler): void {
  instance.configure(
    songConfig.bpm,
    songConfig.numerator,
    songConfig.denominator,
    songConfig.keyLevel,
    songConfig.songId,
    JSON.stringify(songConfig.sections),
  )
}

function applySamplerMix(instance: BrowserSampler): void {
  instance.setMix(mix.click, mix.guide, mix.pad, mix.track)
}

function loadWasm(): Promise<BrowserSamplerModule> {
  wasmPromise ??= (async () => {
    const module = await import('@worshipviewer/chordlib-wasm')
    await module.default()
    return module
  })()
  return wasmPromise
}

function loadWarmPad(): Promise<Uint8Array> {
  warmPadPromise ??= loadAudioSample('pad', 'warm', 'Pad sample', 'mp3')
  return warmPadPromise
}

function loadPadSample(index: number): Promise<Uint8Array> {
  const existing = padSampleLoads.get(index)
  if (existing) return existing
  const id = PAD_PRESET_IDS[index]
  const request = loadAudioSample('pad', id, 'Pad sample', 'mp3')
    .finally(() => padSampleLoads.delete(index))
  padSampleLoads.set(index, request)
  return request
}

function loadCueBank(): Promise<Uint8Array> {
  cueBankPromise ??= requestSampleResponse(
    audioSampleResourceUrl('cue-bank'),
    'Cue bank',
  ).then(async (response) => new Uint8Array(await response.arrayBuffer())).catch((error: unknown) => {
    cueBankPromise = null
    throw error
  })
  return cueBankPromise
}

function loadSamplePack(): Promise<SamplePackBytes> {
  samplePackPromise ??= Promise.all([
    loadAudioSample('click', 'hard', 'Sample'),
    loadAudioSample('click', 'soft', 'Sample'),
  ]).then(([clickHard, clickSoft]) => [clickHard, clickSoft] as SamplePackBytes).catch((error: unknown) => {
    samplePackPromise = null
    throw error
  })
  return samplePackPromise
}

function loadAudioSample(
  category: string,
  id: string,
  description: string,
  format?: 'mp3',
): Promise<Uint8Array> {
  const key = `${category}/${id}?format=${format ?? 'wav'}`
  const existing = audioSampleLoads.get(key)
  if (existing) return existing
  const request = requestAudioSample(category, id, description, format).catch((error: unknown) => {
    audioSampleLoads.delete(key)
    throw error
  })
  audioSampleLoads.set(key, request)
  return request
}

async function requestAudioSample(
  category: string,
  id: string,
  description: string,
  format?: 'mp3',
): Promise<Uint8Array> {
  const response = await requestSampleResponse(audioSampleUrl(category, id, format), description)
  const contentType = response.headers.get('content-type')?.split(';', 1)[0].trim().toLowerCase()
  const expectedContentType = format === 'mp3' ? 'audio/mpeg' : 'audio/wav'
  if (contentType && contentType !== expectedContentType) {
    throw new Error(`${description} response has content type ${contentType}; expected ${expectedContentType}`)
  }
  return new Uint8Array(await response.arrayBuffer())
}

async function requestSampleResponse(url: string, description: string): Promise<Response> {
  for (let retry = 0; retry <= 4; retry += 1) {
    const response = await fetch(url, { credentials: 'include' })
    if (response.status === 429 && retry < 4) {
      await delay(sampleRetryDelay(response.headers.get('retry-after'), retry))
      continue
    }
    if (!response.ok) throw new Error(`${description} request failed (${response.status})`)
    return response
  }
  throw new Error(`${description} request failed after retries`)
}

function sampleRetryDelay(retryAfter: string | null, retry: number): number {
  if (retryAfter) {
    const seconds = Number(retryAfter)
    if (Number.isFinite(seconds)) return Math.max(0, seconds * 1000)
    const retryAt = Date.parse(retryAfter)
    if (Number.isFinite(retryAt)) return Math.max(0, retryAt - Date.now())
  }
  return Math.min(4_000, 250 * 2 ** retry)
}

function delay(milliseconds: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, milliseconds))
}

function audioSampleUrl(category: string, id: string, format?: 'mp3'): string {
  const base = (import.meta.env.VITE_API_BASE_URL ?? '').replace(/\/$/, '')
  const samplePath = `/api/v1/audio-samples/${encodeURIComponent(category)}/${encodeURIComponent(id)}`
  // Bypass a cached WAV response from before the API started honoring format=mp3.
  const path = format ? `${samplePath}?format=${format}&v=${MP3_SAMPLE_CACHE_VERSION}` : samplePath
  return base ? `${base}${path}` : path
}

function audioSampleResourceUrl(resource: string): string {
  const base = (import.meta.env.VITE_API_BASE_URL ?? '').replace(/\/$/, '')
  const path = `/api/v1/audio-samples/${encodeURIComponent(resource)}`
  return base ? `${base}${path}` : path
}

function trackAudioKey(config: BrowserSongTrackConfig): string {
  return JSON.stringify([
    config.songId,
    config.track.id,
    config.sourceKeyLevel,
    config.track.offset_samples,
    config.track.sample_rate_hz,
  ])
}

function samplerTrackId(config: BrowserSongTrackConfig): string {
  return JSON.stringify([
    config.songId,
    config.track.id,
    config.sourceKeyLevel,
    config.track.offset_samples,
    config.firstSectionOffsetBeats,
    config.track.sample_rate_hz,
    config.bpm,
    config.sections,
    config.sectionCountInBeforeStart,
  ])
}

function parsePlayback(value: string): BrowserPlaybackSnapshot {
  const parsed = JSON.parse(value) as Partial<BrowserPlaybackSnapshot>
  return {
    click: parsed.click === true,
    guide: parsed.guide === true,
    pad: parsed.pad === true,
    track: parsed.track === true,
    trackSectionIndex: Number.isSafeInteger(parsed.trackSectionIndex)
      ? parsed.trackSectionIndex
      : null,
  }
}

function sanitizeVolume(value: number, fallback: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : fallback
}

function sanitizeEnvelope(value: number, fallback: number): number {
  return Number.isFinite(value) ? Math.min(10000, Math.max(0, value)) : fallback
}
