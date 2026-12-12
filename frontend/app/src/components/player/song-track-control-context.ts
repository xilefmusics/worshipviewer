import { createContext } from 'react'

export type SongTrackControlContextValue = {
  available: boolean
  hasSections: boolean
  ready: boolean
  playing: boolean
  error: boolean
  audible: boolean
  volume: number
  sectionCountInBeforeStart: boolean
  togglePlayback: (audible?: boolean) => Promise<boolean>
  changeVolume: (nextVolume: number) => void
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
