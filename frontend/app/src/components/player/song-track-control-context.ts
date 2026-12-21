import { createContext, useSyncExternalStore } from 'react'
import type { BrowserPlaybackSnapshot } from '@/lib/player/browser-sampler'
import type { SamplerTrackSection } from '@/lib/player/song-track-sections'

export type SongTrackControlContextValue = {
  available: boolean
  outlineReady: boolean
  hasSections: boolean
  sections: SamplerTrackSection[]
  ready: boolean
  playing: boolean
  error: boolean
  audible: boolean
  volume: number
  sectionCountInBeforeStart: boolean
  togglePlayback: (audible?: boolean, linked?: boolean) => Promise<BrowserPlaybackSnapshot | false>
  changeVolume: (nextVolume: number) => void
}

type SongTrackControlRegistration = {
  update: (value: SongTrackControlContextValue) => void
  unregister: () => void
}

let activeSongTrackControl: SongTrackControlContextValue | null = null
let activeSongTrackControlId: symbol | null = null
const songTrackControlListeners = new Set<() => void>()

function emitSongTrackControlChange() {
  for (const listener of songTrackControlListeners) listener()
}

export function registerSongTrackControl(): SongTrackControlRegistration {
  const id = Symbol('song-track-control')
  activeSongTrackControlId = id
  activeSongTrackControl = null
  emitSongTrackControlChange()

  return {
    update(value) {
      if (activeSongTrackControlId === id && activeSongTrackControl !== value) {
        activeSongTrackControl = value
        emitSongTrackControlChange()
      }
    },
    unregister() {
      if (activeSongTrackControlId === id) {
        activeSongTrackControlId = null
        activeSongTrackControl = null
        emitSongTrackControlChange()
      }
    },
  }
}

function subscribeToSongTrackControl(listener: () => void) {
  songTrackControlListeners.add(listener)
  return () => songTrackControlListeners.delete(listener)
}

function getActiveSongTrackControl() {
  return activeSongTrackControl
}

export function useActiveSongTrackControl() {
  return useSyncExternalStore(
    subscribeToSongTrackControl,
    getActiveSongTrackControl,
    getActiveSongTrackControl,
  )
}

let pendingSongTrackSwitch: Promise<void> | null = null
let deferredSongConfigId: string | null = null

export function deferSongConfigUntilTrackStart(songId: string): void {
  deferredSongConfigId = songId
}

export function shouldDeferSongConfig(songId: string): boolean {
  return deferredSongConfigId === songId
}

export function clearDeferredSongConfig(songId?: string): void {
  if (songId == null || deferredSongConfigId === songId) {
    deferredSongConfigId = null
  }
}

export function beginSongTrackSwitch(stopTrack: () => Promise<unknown>): Promise<void> {
  const previous = pendingSongTrackSwitch ?? Promise.resolve()
  const next = previous
    .catch(() => {})
    .then(stopTrack)
    .then(() => undefined)
  pendingSongTrackSwitch = next
  void next.finally(() => {
    if (pendingSongTrackSwitch === next) pendingSongTrackSwitch = null
  }).catch(() => {})
  return next
}

export function waitForSongTrackSwitch(): Promise<void> {
  return pendingSongTrackSwitch ?? Promise.resolve()
}

export const SongTrackControlContext = createContext<SongTrackControlContextValue | null>(null)
