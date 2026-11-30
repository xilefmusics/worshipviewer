import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { invoke, isTauri } from '@tauri-apps/api/core'

import { mediaAssetDataUrl } from '@/api/media-upload'
import type { AvTimerAudio } from '@/lib/player/av-session-state'
import {
  AvTimerAudioContext,
  type AvTimerAudioContextValue,
} from '@/components/player/av/av-timer-audio-context'
import { readAvAudioRoute } from '@/lib/player/av-audio-route'

function audioSource(audio: AvTimerAudio | null): string | null {
  return audio ? mediaAssetDataUrl(audio.mediaId, audio.assetId) : null
}

export function AvTimerAudioProvider({ children }: { children: ReactNode }) {
  const audioRef = useRef<HTMLAudioElement>(null)
  const currentSourceRef = useRef<string | null>(null)
  const nativeAudio = isTauri()
  const [audio, setAudio] = useState<AvTimerAudio | null>(null)
  const [endsAtMs, setEndsAtMs] = useState<number | null>(null)
  const [playbackError, setPlaybackError] = useState(false)
  const [playing, setPlaying] = useState(false)

  const ensureSource = useCallback((nextAudio: AvTimerAudio | null) => {
    const player = audioRef.current
    const nextSource = audioSource(nextAudio)
    if (!player || currentSourceRef.current === nextSource) return
    player.pause()
    currentSourceRef.current = nextSource
    player.removeAttribute('src')
    if (nextSource) player.src = nextSource
    player.load()
  }, [])

  const selectAudio = useCallback((nextAudio: AvTimerAudio | null, nextEndsAtMs?: number | null) => {
    setAudio(nextAudio)
    setEndsAtMs(nextEndsAtMs ?? null)
    setPlaybackError(false)
    ensureSource(nextAudio)
  }, [ensureSource])

  const playAudio = useCallback((nextAudio: AvTimerAudio | null, nextEndsAtMs: number | null) => {
    selectAudio(nextAudio, nextEndsAtMs)
    const player = audioRef.current
    if (!player || !nextAudio) return
    ensureSource(nextAudio)
    player.currentTime = 0
    if (nativeAudio) {
      const route = readAvAudioRoute()
      void invoke('audio_play_timer_media', {
        request: {
          mediaId: nextAudio.mediaId,
          assetId: nextAudio.assetId,
          deviceId: route.deviceId,
          channelStart: route.channelStart,
          positionSeconds: 0,
          volume: 1,
          muted: false,
          playing: true,
          looped: true,
        },
      }).catch(() => setPlaybackError(true))
    }
    void player.play().catch(() => setPlaybackError(true))
  }, [ensureSource, nativeAudio, selectAudio])

  const pauseAudio = useCallback((reset = false) => {
    const player = audioRef.current
    player?.pause()
    if (player && reset) player.currentTime = 0
    if (nativeAudio) void invoke('audio_stop_timer').catch(() => {})
    setEndsAtMs(null)
  }, [nativeAudio])

  useEffect(() => {
    ensureSource(audio)
  }, [audio, ensureSource])

  useEffect(() => {
    if (endsAtMs == null) return
    const remainingMs = endsAtMs - Date.now()
    if (remainingMs <= 0) {
      audioRef.current?.pause()
      if (nativeAudio) void invoke('audio_stop_timer').catch(() => {})
      return
    }
    const timeout = window.setTimeout(() => {
      audioRef.current?.pause()
      if (nativeAudio) void invoke('audio_stop_timer').catch(() => {})
    }, remainingMs)
    return () => window.clearTimeout(timeout)
  }, [endsAtMs, nativeAudio])

  useEffect(
    () => () => {
      audioRef.current?.pause()
      if (nativeAudio) void invoke('audio_stop_timer').catch(() => {})
    },
    [nativeAudio],
  )

  const value = useMemo<AvTimerAudioContextValue>(
    () => ({ selectAudio, playAudio, pauseAudio, playbackError, playing }),
    [pauseAudio, playAudio, playbackError, playing, selectAudio],
  )

  return (
    <AvTimerAudioContext.Provider value={value}>
      {children}
      <audio
        ref={audioRef}
        className="sr-only"
        preload="auto"
        loop
        muted={nativeAudio}
        aria-hidden="true"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
      />
    </AvTimerAudioContext.Provider>
  )
}
