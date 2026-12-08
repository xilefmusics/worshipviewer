import { invoke, isTauri } from '@tauri-apps/api/core'
import { createPortal } from 'react-dom'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { SongTrack } from '@/api/song-tracks'
import { songTrackDataUrl } from '@/api/media-upload'
import { readAvAudioRoute } from '@/lib/player/av-audio-route'
import { Button } from '@/components/ui/button'
import { PopoverContent, PopoverRoot, PopoverTrigger } from '@/components/ui/popover'
import { AudioLinesIcon } from '@/components/icons/lucide-animated/audio-lines-icon'
import {
  PLAYER_HEADER_ICON_SIZE,
  playerHeaderIconButtonClass,
  playerHeaderIconClass,
} from '@/lib/player/player-chrome'

function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '0:00'
  const whole = Math.floor(seconds)
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`
}

export function SongTrackControls({
  songId,
  track,
  online = true,
  compact = false,
  portalTarget = null,
}: {
  songId: string
  track: SongTrack | null | undefined
  online?: boolean
  compact?: boolean
  portalTarget?: HTMLElement | null
}) {
  return (
    <SongTrackPlayback
      key={`${songId}:${track?.id ?? 'none'}`}
      songId={songId}
      track={track}
      online={online}
      compact={compact}
      portalTarget={portalTarget}
    />
  )
}

function SongTrackPlayback({
  songId,
  track,
  online,
  compact,
  portalTarget,
}: {
  songId: string
  track: SongTrack | null | undefined
  online: boolean
  compact: boolean
  portalTarget: HTMLElement | null
}) {
  const { t } = useTranslation()
  const audioRef = useRef<HTMLAudioElement>(null)
  const trackId = track?.id
  const nativeAudio = isTauri()
  const [position, setPosition] = useState(0)
  const [duration, setDuration] = useState(0)
  const [volume, setVolume] = useState(1)
  const [playing, setPlaying] = useState(false)
  const [error, setError] = useState(false)
  const [loaded, setLoaded] = useState(false)

  useEffect(() => {
    const audio = audioRef.current
    if (audio) {
      audio.pause()
      audio.currentTime = 0
    }
    return () => {
      if (nativeAudio) void invoke('audio_stop').catch(() => {})
    }
  }, [songId, track?.id, nativeAudio])

  useEffect(() => {
    if (!nativeAudio || !trackId || !online) return
    const timer = window.setInterval(() => {
      void invoke<{ positionSeconds: number; playing: boolean; ended: boolean; error: boolean } | null>(
        'audio_playback_state',
      ).then((snapshot) => {
        if (!snapshot) return
        setPosition(snapshot.positionSeconds)
        setPlaying(snapshot.playing)
        if (snapshot.ended) setPlaying(false)
        if (snapshot.error) setError(true)
      }).catch(() => {})
    }, 250)
    return () => window.clearInterval(timer)
  }, [nativeAudio, online, songId, trackId])

  if (!track || !online) return null

  const sendNative = async (nextPosition: number, nextPlaying: boolean, nextVolume = volume) => {
    const route = readAvAudioRoute()
    await invoke('audio_play_song_track', {
      request: {
        songId,
        deviceId: route.deviceId,
        channelStart: route.channelStart,
        positionSeconds: nextPosition,
        volume: nextVolume,
        muted: nextVolume === 0,
        playing: nextPlaying,
      },
    })
    setLoaded(true)
    setError(false)
    setPlaying(nextPlaying)
  }

  const togglePlayback = async () => {
    setError(false)
    try {
      if (nativeAudio) {
        if (loaded) await sendNative(position, !playing)
        else await sendNative(0, true)
      } else {
        const audio = audioRef.current
        if (!audio) return
        if (audio.paused) {
          await audio.play()
        } else {
          audio.pause()
        }
      }
    } catch {
      setError(true)
      setPlaying(false)
    }
  }

  const seek = async (nextPosition: number) => {
    setPosition(nextPosition)
    if (nativeAudio) {
      if (loaded) {
        try {
          await sendNative(nextPosition, playing)
        } catch {
          setError(true)
        }
      }
    } else if (audioRef.current) {
      audioRef.current.currentTime = nextPosition
    }
  }

  const changeVolume = async (nextVolume: number) => {
    setVolume(nextVolume)
    if (nativeAudio && loaded) {
      try {
        await sendNative(position, playing, nextVolume)
      } catch {
        setError(true)
      }
    } else if (audioRef.current) {
      audioRef.current.volume = nextVolume
    }
  }

  const controls = (
    <div className="flex min-w-0 items-center gap-1.5" data-testid="song-track-controls">
      <Button
        type="button"
        size="sm"
        variant="outline"
        aria-label={t(playing ? 'player.track.pause' : 'player.track.play')}
        onClick={() => void togglePlayback()}
      >
        {t(playing ? 'player.track.pause' : 'player.track.play')}
      </Button>
      <Button
        type="button"
        size="sm"
        variant="ghost"
        aria-label={t('player.track.restart')}
        onClick={() => void seek(0).then(() => nativeAudio && loaded ? sendNative(0, true) : undefined)}
      >
        ↺
      </Button>
      <span className="whitespace-nowrap text-xs tabular-nums text-[var(--color-muted-foreground)]">
        {formatTime(position)} / {formatTime(duration)}
      </span>
      <input
        aria-label={t('player.track.position')}
        type="range"
        min={0}
        max={duration || 0}
        step={0.05}
        value={Math.min(position, duration || position)}
        disabled={!duration}
        onChange={(event) => void seek(Number(event.currentTarget.value))}
        className="w-20 accent-[var(--color-primary)]"
      />
      <input
        aria-label={t('player.track.volume')}
        type="range"
        min={0}
        max={1}
        step={0.05}
        value={volume}
        onChange={(event) => void changeVolume(Number(event.currentTarget.value))}
        className="w-14 accent-[var(--color-primary)]"
      />
      {error ? <span role="alert" className="sr-only">{t('player.track.failed')}</span> : null}
    </div>
  )

  return (
    <>
      <audio
        ref={audioRef}
        src={songTrackDataUrl(songId)}
        preload="metadata"
        onLoadedMetadata={(event) => {
          setDuration(Number.isFinite(event.currentTarget.duration) ? event.currentTarget.duration : 0)
        }}
        onTimeUpdate={(event) => setPosition(event.currentTarget.currentTime)}
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => setPlaying(false)}
        onError={() => setError(true)}
        className="hidden"
      />
      {compact ? (
        portalTarget
          ? createPortal(
              <PopoverRoot>
                <PopoverTrigger asChild>
                  <Button
                    type="button"
                    variant="outline"
                    size="icon"
                    className={playerHeaderIconButtonClass}
                    aria-label={t('player.track.title')}
                    title={t(playing ? 'player.track.pause' : 'player.track.play')}
                  >
                    <AudioLinesIcon size={PLAYER_HEADER_ICON_SIZE} className={playerHeaderIconClass} />
                  </Button>
                </PopoverTrigger>
                <PopoverContent align="end" className="w-max max-w-[calc(100vw-2rem)] p-2">
                  <div className="grid gap-1">
                    <p className="px-1 text-xs font-medium text-[var(--color-muted-foreground)]">
                      {t('player.track.title')}
                    </p>
                    {controls}
                  </div>
                </PopoverContent>
              </PopoverRoot>,
              portalTarget,
            )
          : null
      ) : (
        <div
          className="flex min-w-0 items-center gap-1.5 rounded-md border border-[var(--color-border)] px-1.5 py-1"
          aria-label={t('player.track.title')}
        >
          {controls}
        </div>
      )}
    </>
  )
}
