import { useEffect, useState } from 'react'

import { getLocalStorage, safeGetItem, safeSetItem } from '@/lib/browser-storage'

const STORAGE_KEY = 'songAudioMix'
const CHANGE_EVENT = 'songAudioMixChanged'

export type AudioMix = { click: number; track: number; guide: number; pad: number }

export const DEFAULT_AUDIO_MIX: AudioMix = {
  click: 0.8,
  track: 0.8,
  guide: 0.8,
  pad: 0.35,
}

export function readAudioMix(): AudioMix {
  const raw = safeGetItem(STORAGE_KEY, getLocalStorage())
  if (!raw) return DEFAULT_AUDIO_MIX
  try {
    const value = JSON.parse(raw) as Partial<AudioMix>
    return {
      click: normalized(value.click, DEFAULT_AUDIO_MIX.click),
      track: normalized(value.track, DEFAULT_AUDIO_MIX.track),
      guide: normalized(value.guide, DEFAULT_AUDIO_MIX.guide),
      pad: normalized(value.pad, DEFAULT_AUDIO_MIX.pad),
    }
  } catch {
    return DEFAULT_AUDIO_MIX
  }
}

export function writeAudioMix(mix: AudioMix): void {
  safeSetItem(STORAGE_KEY, JSON.stringify(mix), getLocalStorage())
  if (typeof window !== 'undefined') window.dispatchEvent(new Event(CHANGE_EVENT))
}

export function useAudioMixSettings() {
  const [mix, setMixState] = useState(readAudioMix)

  useEffect(() => {
    const refresh = () => setMixState(readAudioMix())
    window.addEventListener(CHANGE_EVENT, refresh)
    window.addEventListener('storage', refresh)
    return () => {
      window.removeEventListener(CHANGE_EVENT, refresh)
      window.removeEventListener('storage', refresh)
    }
  }, [])

  function setMix(next: AudioMix): void {
    writeAudioMix(next)
    setMixState(next)
  }

  return { mix, setMix }
}

function normalized(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value)
    ? Math.max(0, Math.min(1, value))
    : fallback
}
