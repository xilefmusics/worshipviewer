import { createContext, useContext } from 'react'

import type { AvTimerAudio } from '@/lib/player/av-session-state'

export type AvTimerAudioContextValue = {
  selectAudio: (audio: AvTimerAudio | null, endsAtMs?: number | null) => void
  playAudio: (audio: AvTimerAudio | null, endsAtMs: number | null) => void
  pauseAudio: (reset?: boolean) => void
  playbackError: boolean
  playing: boolean
}

export const EMPTY_AV_TIMER_AUDIO_CONTEXT: AvTimerAudioContextValue = {
  selectAudio: () => {},
  playAudio: () => {},
  pauseAudio: () => {},
  playbackError: false,
  playing: false,
}

export const AvTimerAudioContext = createContext<AvTimerAudioContextValue>(EMPTY_AV_TIMER_AUDIO_CONTEXT)

export function useAvTimerAudio(): AvTimerAudioContextValue {
  return useContext(AvTimerAudioContext)
}
