import { useEffect, useState } from 'react'

import { getLocalStorage, safeGetItem, safeSetItem } from '@/lib/browser-storage'

const STORAGE_KEY = 'songAudioSampleSettings'
const CHANGE_EVENT = 'songAudioSampleSettingsChanged'

export const PAD_PRESET_IDS = [
  'warm',
  'bright',
  'dark',
  'choir',
  'organ',
  'guitar',
  'strings',
  'pure',
  'evolving',
  'reverse-piano',
  'simple',
  'classic',
] as const

export type PadPresetId = (typeof PAD_PRESET_IDS)[number]
export type ClickMode = 'soft' | 'hard' | 'weighted'
export type AudioSampleSettings = {
  pad: PadPresetId
  clickMode: ClickMode
  brightness: number
  attack: number
  release: number
}

export const DEFAULT_AUDIO_SAMPLE_SETTINGS: AudioSampleSettings = {
  pad: 'warm',
  clickMode: 'weighted',
  brightness: 0.5,
  attack: 5039,
  release: 5039,
}

export function readAudioSampleSettings(): AudioSampleSettings {
  const raw = safeGetItem(STORAGE_KEY, getLocalStorage())
  if (!raw) return DEFAULT_AUDIO_SAMPLE_SETTINGS
  try {
    const value = JSON.parse(raw) as Partial<AudioSampleSettings>
    return {
      pad: isPadPresetId(value.pad) ? value.pad : DEFAULT_AUDIO_SAMPLE_SETTINGS.pad,
      clickMode: isClickMode(value.clickMode)
        ? value.clickMode
        : DEFAULT_AUDIO_SAMPLE_SETTINGS.clickMode,
      brightness: isBrightness(value.brightness)
        ? value.brightness
        : DEFAULT_AUDIO_SAMPLE_SETTINGS.brightness,
      attack: isEnvelope(value.attack) ? value.attack : DEFAULT_AUDIO_SAMPLE_SETTINGS.attack,
      release: isEnvelope(value.release) ? value.release : DEFAULT_AUDIO_SAMPLE_SETTINGS.release,
    }
  } catch {
    return DEFAULT_AUDIO_SAMPLE_SETTINGS
  }
}

export function useAudioSampleSettings() {
  const [settings, setSettings] = useState(readAudioSampleSettings)

  useEffect(() => {
    const refresh = () => setSettings(readAudioSampleSettings())
    window.addEventListener(CHANGE_EVENT, refresh)
    window.addEventListener('storage', refresh)
    return () => {
      window.removeEventListener(CHANGE_EVENT, refresh)
      window.removeEventListener('storage', refresh)
    }
  }, [])

  function update(next: AudioSampleSettings): void {
    safeSetItem(STORAGE_KEY, JSON.stringify(next), getLocalStorage())
    setSettings(next)
    if (typeof window !== 'undefined') window.dispatchEvent(new Event(CHANGE_EVENT))
  }

  return { settings, update }
}

export function padPresetIndex(pad: PadPresetId): number {
  return PAD_PRESET_IDS.indexOf(pad)
}

export function padPresetId(index: number): PadPresetId {
  return PAD_PRESET_IDS[index] ?? DEFAULT_AUDIO_SAMPLE_SETTINGS.pad
}

function isPadPresetId(value: unknown): value is PadPresetId {
  return typeof value === 'string' && PAD_PRESET_IDS.includes(value as PadPresetId)
}

function isClickMode(value: unknown): value is ClickMode {
  return value === 'soft' || value === 'hard' || value === 'weighted'
}

function isBrightness(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 1
}

function isEnvelope(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 10000
}
