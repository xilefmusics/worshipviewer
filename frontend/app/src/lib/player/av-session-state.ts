import { getLocalStorage, safeGetItem, safeSetItem } from '@/lib/browser-storage'
import type { PlayerEntityType } from '@/lib/player-route'
import type { AvScreenState } from '@/lib/player/av-preferences'
import type { AvProjectionPlaybackIntent } from '@/lib/player/av-projection-protocol'
import { parseOptionalPlayerIndex } from '@/lib/player/player-editor-return'

export type AvSessionState = {
  itemIndex: number
  slideIndex: number
  screenState: AvScreenState
}

export type AvTimerAudio = {
  mediaId: string
  assetId: string
  title: string
}

export type AvTimerItemState = {
  id: string
  audio: AvTimerAudio | null
  durationSeconds: number
  endsAtMs: number | null
}

export type SavedAvSessionState = AvSessionState & {
  /** The last slide sent to the output, which may differ from the controller selection. */
  projected?: AvSessionState
  timerItems: AvTimerItemState[]
  selectedTimerId: string | null
  livePlayback: AvProjectionPlaybackIntent | null
  controllerVolume: number
  controllerMuted: boolean
  controllerLoop: boolean
}

const ACTIVE_SESSION_STORAGE_KEY = 'playerAvActiveSession'

export function avSessionStorageKey(type: PlayerEntityType, id: string): string {
  return `playerAvSession:${type}:${id}`
}

function playerSessionIdentity(type: PlayerEntityType, id: string): string {
  return `${type}\u0000${id}`
}

export function isActiveAvSession(type: PlayerEntityType, id: string): boolean {
  return safeGetItem(ACTIVE_SESSION_STORAGE_KEY, getLocalStorage()) === playerSessionIdentity(type, id)
}

export function markActiveAvSession(type: PlayerEntityType, id: string): void {
  safeSetItem(ACTIVE_SESSION_STORAGE_KEY, playerSessionIdentity(type, id), getLocalStorage())
}

function parseScreenState(raw: unknown): AvScreenState {
  if (raw === 'live' || raw === 'blank' || raw === 'blackout') return raw
  return 'live'
}

function parseSession(raw: unknown): AvSessionState | undefined {
  if (!raw || typeof raw !== 'object') return undefined
  const parsed = raw as Record<string, unknown>
  return {
    itemIndex: parseOptionalPlayerIndex(parsed.itemIndex) ?? 0,
    slideIndex: parseOptionalPlayerIndex(parsed.slideIndex) ?? 0,
    screenState: parseScreenState(parsed.screenState ?? (parsed.blackout ? 'blackout' : undefined)),
  }
}

function parseTimerAudio(raw: unknown): AvTimerAudio | null {
  if (!raw || typeof raw !== 'object') return null
  const audio = raw as Record<string, unknown>
  if (
    typeof audio.mediaId !== 'string' ||
    typeof audio.assetId !== 'string' ||
    typeof audio.title !== 'string'
  ) return null
  return { mediaId: audio.mediaId, assetId: audio.assetId, title: audio.title }
}

function parseTimerItems(raw: unknown): AvTimerItemState[] {
  if (!Array.isArray(raw)) return []
  return raw.flatMap((value): AvTimerItemState[] => {
    if (!value || typeof value !== 'object') return []
    const item = value as Record<string, unknown>
    if (typeof item.id !== 'string' || item.id === '') return []
    if (typeof item.durationSeconds !== 'number' || !Number.isFinite(item.durationSeconds) || item.durationSeconds <= 0) return []
    const endsAtMs = typeof item.endsAtMs === 'number' && Number.isFinite(item.endsAtMs)
      ? item.endsAtMs
      : null
    return [{
      id: item.id,
      audio: parseTimerAudio(item.audio),
      durationSeconds: Math.trunc(item.durationSeconds),
      endsAtMs,
    }]
  })
}

function parsePlayback(raw: unknown): AvProjectionPlaybackIntent | null {
  if (!raw || typeof raw !== 'object') return null
  const playback = raw as Record<string, unknown>
  const actions = ['play', 'pause', 'resume', 'seek', 'restart', 'configure']
  if (
    !actions.includes(String(playback.action)) ||
    typeof playback.volume !== 'number' || !Number.isFinite(playback.volume) ||
    typeof playback.muted !== 'boolean' ||
    typeof playback.loop !== 'boolean'
  ) return null
  const positionMs = typeof playback.positionMs === 'number' && Number.isFinite(playback.positionMs)
    ? Math.max(0, playback.positionMs)
    : undefined
  const issuedAtMs = typeof playback.issuedAtMs === 'number' && Number.isFinite(playback.issuedAtMs)
    ? playback.issuedAtMs
    : undefined
  return {
    action: playback.action as AvProjectionPlaybackIntent['action'],
    volume: Math.max(0, Math.min(1, playback.volume)),
    muted: playback.muted,
    loop: playback.loop,
    ...(positionMs == null ? {} : { positionMs }),
    ...(issuedAtMs == null ? {} : { issuedAtMs }),
  }
}

function parseControllerVolume(raw: unknown): number {
  return typeof raw === 'number' && Number.isFinite(raw)
    ? Math.max(0, Math.min(1, raw))
    : 1
}

function defaultSessionState(): SavedAvSessionState {
  return {
    itemIndex: 0,
    slideIndex: 0,
    screenState: 'live',
    timerItems: [],
    selectedTimerId: null,
    livePlayback: null,
    controllerVolume: 1,
    controllerMuted: false,
    controllerLoop: false,
  }
}

export function readAvSessionState(
  type: PlayerEntityType,
  id: string,
  storage: Pick<Storage, 'getItem'> | null = getLocalStorage(),
): SavedAvSessionState {
  try {
    const raw = safeGetItem(avSessionStorageKey(type, id), storage)
    if (!raw) return defaultSessionState()
    const parsed = JSON.parse(raw) as Record<string, unknown>
    const session = parseSession(parsed)
    if (!session) return defaultSessionState()
    const timerItems = parseTimerItems(parsed.timerItems)
    const selectedTimerId = typeof parsed.selectedTimerId === 'string' && timerItems.some((item) => item.id === parsed.selectedTimerId)
      ? parsed.selectedTimerId
      : null
    const projected = parseSession(parsed.projected)
    return {
      ...session,
      ...(projected ? { projected } : {}),
      timerItems,
      selectedTimerId,
      livePlayback: parsePlayback(parsed.livePlayback),
      controllerVolume: parseControllerVolume(parsed.controllerVolume),
      controllerMuted: typeof parsed.controllerMuted === 'boolean' ? parsed.controllerMuted : false,
      controllerLoop: typeof parsed.controllerLoop === 'boolean' ? parsed.controllerLoop : false,
    }
  } catch {
    return defaultSessionState()
  }
}

export function writeAvSessionState(
  type: PlayerEntityType,
  id: string,
  state: SavedAvSessionState,
  storage: Pick<Storage, 'setItem'> | null = getLocalStorage(),
): void {
  safeSetItem(avSessionStorageKey(type, id), JSON.stringify(state), storage)
}
