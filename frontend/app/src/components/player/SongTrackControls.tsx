import { invoke, isTauri } from '@tauri-apps/api/core'
import { createPortal } from 'react-dom'
import { type ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { components } from '@/api/schema'
import type { SongTrack } from '@/api/song-tracks'
import { getChordEngine } from '@/lib/chord-engine'
import type { ChordSongData } from '@/ports/chord-engine'
import { readSampleOutputRoutes } from '@/lib/player/audio-sample-output-routes'
import { useAudioMixSettings } from '@/lib/player/audio-mix-settings'
import { samplerKeyLevelFromKey, samplerKeyLevelFromSongData } from '@/lib/player/sampler-key'
import {
  configureBrowserSampler,
  getBrowserSamplerPlayback,
  prepareBrowserSampler,
  prepareBrowserSongTrack,
  retainBrowserSampler,
  setBrowserSamplerMix,
  stopBrowserSamplerTrack,
  toggleBrowserSampler,
} from '@/lib/player/browser-sampler'
import type { BrowserPlaybackSnapshot, BrowserSongTrackConfig } from '@/lib/player/browser-sampler'
import {
  samplerSectionsFromOutline,
  type SamplerTrackSection,
} from '@/lib/player/song-track-sections'
import { Button } from '@/components/ui/button'
import { PopoverContent, PopoverRoot, PopoverTrigger } from '@/components/ui/popover'
import { AudioLinesIcon } from '@/components/icons/lucide-animated/audio-lines-icon'
import {
  PLAYER_HEADER_ICON_SIZE,
  playerHeaderIconButtonClass,
  playerHeaderIconClass,
} from '@/lib/player/player-chrome'
import {
  beginSongTrackSwitch,
  clearDeferredSongConfig,
  deferSongConfigUntilTrackStart,
  registerSongTrackControl,
  shouldDeferSongConfig,
  SongTrackControlContext,
  type SongTrackControlContextValue,
} from '@/components/player/song-track-control-context'

type Song = components['schemas']['Song']
const EMPTY_TRACK_SECTIONS: SamplerTrackSection[] = []

type TrackSwitchTransition = {
  id: number
  audible: boolean
}

export function SongTrackControls({
  songId,
  track,
  song,
  soundingKey,
  tempoBpm,
  online = true,
  compact = false,
  portalTarget = null,
  children,
}: {
  songId: string
  track: SongTrack | null | undefined
  song?: Song
  soundingKey?: string | null
  tempoBpm?: number
  online?: boolean
  compact?: boolean
  portalTarget?: HTMLElement | null
  children?: ReactNode
}) {
  return (
    <SongTrackPlayback
      songId={songId}
      track={track}
      song={song}
      soundingKey={soundingKey}
      tempoBpm={tempoBpm}
      online={online}
      compact={compact}
      portalTarget={portalTarget}
    >
      {children}
    </SongTrackPlayback>
  )
}

function SongTrackPlayback({
  songId,
  track,
  song,
  soundingKey,
  tempoBpm,
  online,
  compact,
  portalTarget,
  children,
}: {
  songId: string
  track: SongTrack | null | undefined
  song?: Song
  soundingKey?: string | null
  tempoBpm?: number
  online: boolean
  compact: boolean
  portalTarget: HTMLElement | null
  children?: ReactNode
}) {
  const { t } = useTranslation()
  const { mix, setMix } = useAudioMixSettings()
  const sectionCountInBeforeStart = true
  const trackId = track?.id
  const hasTrack = Boolean(track)
  const nativeAudio = isTauri()
  const sourceKeyLevel = samplerKeyLevelFromSongData(song?.data as Record<string, unknown> | undefined)
  const keyLevel = samplerKeyLevelFromKey(soundingKey) ?? sourceKeyLevel
  const tempo = Math.max(20, Math.min(400, tempoBpm ?? song?.data.tempo ?? 120))
  const hasSong = Boolean(song)
  const timeNumerator = song?.data.time?.length === 2 ? Number(song.data.time[0]) : 4
  const timeDenominator = song?.data.time?.length === 2 ? Number(song.data.time[1]) : 4
  const songData = song?.data
  const timeKey = `${timeNumerator}/${timeDenominator}`
  const [sectionSnapshot, setSectionSnapshot] = useState<{
    songData: unknown
    timeKey: string
    sections: SamplerTrackSection[]
  } | null>(null)
  useEffect(() => {
    if (!songData) return
    let active = true
    void getChordEngine().then((engine) => {
      const sections = samplerSectionsFromOutline(
        engine.songOutline(songData as ChordSongData),
        timeNumerator,
        timeDenominator,
      )
      if (active) setSectionSnapshot({ songData, timeKey, sections })
    }).catch(() => {
      if (active) setSectionSnapshot({ songData, timeKey, sections: EMPTY_TRACK_SECTIONS })
    })
    return () => { active = false }
  }, [songData, timeDenominator, timeKey, timeNumerator])
  const trackSectionsReady = !songData || (
    sectionSnapshot?.songData === songData && sectionSnapshot.timeKey === timeKey
  )
  const trackSections = songData && trackSectionsReady
    ? sectionSnapshot?.sections ?? EMPTY_TRACK_SECTIONS
    : EMPTY_TRACK_SECTIONS
  const trackOffsetSamples = track?.offset_samples
  const firstSectionOffsetBeats = track?.first_section_offset_beats ?? 0
  const trackSampleRateHz = track?.sample_rate_hz
  const volume = mix.track
  const [playbackState, setPlaybackState] = useState(() => ({
    songId,
    trackId,
    playing: false,
    audible: false,
  }))
  const playing = playbackState.songId === songId && playbackState.trackId === trackId
    ? playbackState.playing
    : false
  const trackAudible = playbackState.songId === songId && playbackState.trackId === trackId
    ? playbackState.audible
    : false
  const samplerTrackActiveRef = useRef(false)
  const songTrackControlRegistrationRef = useRef<ReturnType<typeof registerSongTrackControl> | null>(null)
  const setPlaying = useCallback((nextPlaying: boolean, nextAudible?: boolean) => {
    samplerTrackActiveRef.current = nextPlaying
    setPlaybackState((current) => ({
      songId,
      trackId,
      playing: nextPlaying,
      audible: nextPlaying
        ? nextAudible ?? (current.songId === songId && current.trackId === trackId
          ? current.audible
          : true)
        : false,
    }))
  }, [songId, trackId])
  const [failedTrack, setFailedTrack] = useState<string | null>(null)
  const errorKey = JSON.stringify([songId, trackId])
  const error = failedTrack === errorKey
  const setError = useCallback((failed: boolean) => {
    setFailedTrack(failed ? errorKey : null)
  }, [errorKey])
  const [loadedTrackKey, setLoadedTrackKey] = useState<string | null>(null)
  const trackLoadKey = [
    songId,
    trackId ?? '',
    tempo,
    sourceKeyLevel,
    trackOffsetSamples ?? '',
    firstSectionOffsetBeats,
    trackSampleRateHz ?? '',
    JSON.stringify(trackSections),
    sectionCountInBeforeStart,
  ].join(':')
  // Returning to A while B is decoding needs a fresh readiness check for A.
  const browserLoad = useMemo(() => ({ trackLoadKey, online }), [trackLoadKey, online])
  const [readyBrowserLoad, setReadyBrowserLoad] = useState<typeof browserLoad | null>(null)
  const loaded = nativeAudio
    ? loadedTrackKey === trackLoadKey
    : readyBrowserLoad === browserLoad
  const browserTrackConfig = useMemo<BrowserSongTrackConfig | null>(
    () => track ? {
      songId,
      track,
      bpm: tempo,
      sourceKeyLevel,
      firstSectionOffsetBeats,
      sections: trackSections,
      sectionCountInBeforeStart,
    } : null,
    [
      firstSectionOffsetBeats,
      sectionCountInBeforeStart,
      songId,
      sourceKeyLevel,
      tempo,
      track,
      trackSections,
    ],
  )
  const previousTrackRef = useRef({ songId, trackId })
  const pendingAutoPlayRef = useRef<boolean | null>(null)
  const trackSwitchSequenceRef = useRef(0)
  const trackSwitchRef = useRef<TrackSwitchTransition | null>(null)
  const [trackSwitch, setTrackSwitchState] = useState<TrackSwitchTransition | null>(null)
  const updateTrackSwitch = useCallback((transition: TrackSwitchTransition | null) => {
    trackSwitchRef.current = transition
    // Block commands synchronously, then publish the transition if still current.
    queueMicrotask(() => {
      if (trackSwitchRef.current === transition) setTrackSwitchState(transition)
    })
  }, [])

  useLayoutEffect(() => {
    const previous = previousTrackRef.current
    if (previous.songId === songId && previous.trackId === trackId && online) return
    previousTrackRef.current = { songId, trackId }
    if (!nativeAudio) {
      if (previous.songId !== songId || previous.trackId != null || !online) {
        stopBrowserSamplerTrack()
        samplerTrackActiveRef.current = false
      }
      return
    }
    const activeTransition = trackSwitchRef.current
    const wasPlaying = activeTransition != null || pendingAutoPlayRef.current != null || (
      playbackState.songId === previous.songId &&
      playbackState.trackId === previous.trackId && playbackState.playing
    ) || samplerTrackActiveRef.current
    const audible = activeTransition?.audible ?? pendingAutoPlayRef.current ?? (
      playbackState.songId === previous.songId && playbackState.trackId === previous.trackId
        ? playbackState.audible
        : true
    )
    if (online && wasPlaying && (previous.songId !== songId || previous.trackId !== trackId)) {
      const transition = {
        id: ++trackSwitchSequenceRef.current,
        audible,
      }
      clearDeferredSongConfig()
      if (hasTrack && hasSong) deferSongConfigUntilTrackStart(songId)
      updateTrackSwitch(transition)
      pendingAutoPlayRef.current = hasTrack ? audible : null
      const preloadPromise = previous.songId !== songId && hasTrack && hasSong && trackSectionsReady &&
        trackOffsetSamples != null && trackSampleRateHz != null
        ? invoke<void>('audio_sample_load_song_track', {
          request: {
            songId,
            trackId,
            tempo,
            trackKeyLevel: sourceKeyLevel,
            offsetSamples: trackOffsetSamples,
            firstSectionOffsetBeats,
            sampleRateHz: trackSampleRateHz,
            sections: trackSections,
            sectionCountInBeforeStart,
            autoStartIfPlaying: false,
          },
        }).catch((error: unknown) => {
          setError(true)
          throw error
        })
        : Promise.resolve()
      const stopPromise = beginSongTrackSwitch(() => invoke('audio_sample_stop_track'))
      void Promise.all([stopPromise, preloadPromise]).then(() => {
        if (trackSwitchRef.current?.id !== transition.id) return
        samplerTrackActiveRef.current = false
        setPlaying(false)
        updateTrackSwitch(null)
      }).catch(() => {
        if (trackSwitchRef.current?.id !== transition.id) return
        setError(true)
        samplerTrackActiveRef.current = false
        setPlaying(false)
        pendingAutoPlayRef.current = null
        clearDeferredSongConfig(songId)
        updateTrackSwitch(null)
      })
      return
    }
    clearDeferredSongConfig()
    if (!hasTrack || !online) {
      trackSwitchSequenceRef.current += 1
      updateTrackSwitch(null)
      pendingAutoPlayRef.current = null
      void invoke('audio_sample_stop_track')
        .then(() => setPlaying(false))
        .catch(() => setError(true))
      return
    }
    trackSwitchSequenceRef.current += 1
    updateTrackSwitch(null)
  }, [
    firstSectionOffsetBeats,
    setError,
    hasSong,
    hasTrack,
    nativeAudio,
    online,
    playbackState,
    sectionCountInBeforeStart,
    setPlaying,
    songId,
    sourceKeyLevel,
    tempo,
    trackId,
    trackOffsetSamples,
    trackSampleRateHz,
    trackSections,
    trackSectionsReady,
    updateTrackSwitch,
  ])

  useEffect(() => {
    const release = nativeAudio ? undefined : retainBrowserSampler()
    return () => {
      const activeTransition = trackSwitchRef.current
      if (activeTransition) {
        trackSwitchSequenceRef.current += 1
        trackSwitchRef.current = null
        pendingAutoPlayRef.current = null
      }
      if (samplerTrackActiveRef.current) {
        if (nativeAudio) void invoke('audio_sample_stop_track').catch(() => {})
        else stopBrowserSamplerTrack()
      }
      release?.()
    }
  }, [nativeAudio])

  useEffect(() => () => clearDeferredSongConfig(songId), [songId])

  useEffect(() => {
    if (nativeAudio || !browserTrackConfig || !online || !trackSectionsReady) return
    let active = true
    void Promise.all([
      prepareBrowserSampler(),
      prepareBrowserSongTrack(browserTrackConfig),
    ]).then(() => {
      if (!active) return
      setReadyBrowserLoad(browserLoad)
      setError(false)
    }).catch(() => {
      if (active) setError(true)
    })
    return () => { active = false }
  }, [browserLoad, browserTrackConfig, nativeAudio, online, setError, trackSectionsReady])

  useEffect(() => {
    if (!nativeAudio || !trackId || !online) return
    const timer = window.setInterval(() => {
      void invoke<BrowserPlaybackSnapshot>('audio_sample_state')
        .then((snapshot) => {
          if (!trackSwitchRef.current) setPlaying(snapshot.track)
        })
        .catch(() => {})
    }, 400)
    return () => window.clearInterval(timer)
  }, [nativeAudio, online, setPlaying, songId, trackId])

  useEffect(() => {
    if (!nativeAudio && online && !trackSwitchRef.current) setBrowserSamplerMix(mix)
  }, [mix, nativeAudio, online])

  useEffect(() => {
    if (nativeAudio || !online || trackSwitchRef.current || shouldDeferSongConfig(songId)) return
    configureBrowserSampler({
      songId,
      bpm: tempo,
      numerator: timeNumerator,
      denominator: timeDenominator,
      keyLevel,
      sections: trackSections,
    })
  }, [
    keyLevel,
    nativeAudio,
    online,
    songId,
    tempo,
    timeDenominator,
    timeNumerator,
    trackSections,
    trackSwitch,
  ])

  useEffect(() => {
    if (nativeAudio || !online || !trackId) return
    const refresh = () => {
      if (!trackSwitchRef.current) setPlaying(getBrowserSamplerPlayback().track)
    }
    refresh()
    const timer = window.setInterval(refresh, 400)
    return () => window.clearInterval(timer)
  }, [nativeAudio, online, setPlaying, songId, trackId])

  useEffect(() => {
    if (!nativeAudio || !online || !hasSong || !trackSectionsReady || trackSwitchRef.current) return
    let active = true
    const deferredConfig = shouldDeferSongConfig(songId)
    const songRequest = {
      songId,
      tempo,
      time: [timeNumerator, timeDenominator],
      keyLevel,
      sections: trackSections,
    }
    const trackRequest = !trackId || trackOffsetSamples == null || trackSampleRateHz == null
      ? null
      : {
        songId,
        trackId,
        tempo,
        trackKeyLevel: sourceKeyLevel,
        offsetSamples: trackOffsetSamples,
        firstSectionOffsetBeats,
        sampleRateHz: trackSampleRateHz,
        sections: trackSections,
        sectionCountInBeforeStart,
        autoStartIfPlaying: !deferredConfig,
      }
    const configure = async () => {
      await invoke('audio_sample_set_output_routes', { routes: readSampleOutputRoutes() })
      if (!deferredConfig) {
        await invoke('audio_sample_set_song', { request: songRequest })
      }
      if (trackRequest) {
        await invoke('audio_sample_load_song_track', { request: trackRequest })
      }
    }
    void configure().then(() => {
      if (active && trackId) {
        setLoadedTrackKey(trackLoadKey)
        setError(false)
        if (pendingAutoPlayRef.current != null && !trackSwitchRef.current) {
          const audible = pendingAutoPlayRef.current
          pendingAutoPlayRef.current = null
          if (shouldDeferSongConfig(songId) && trackRequest) {
            void invoke<BrowserPlaybackSnapshot>('audio_sample_play_track_with_key_and_bpm', {
              request: {
                song: songRequest,
                track: { ...trackRequest, autoStartIfPlaying: false },
                audible,
              },
            }).then((snapshot) => {
              if (!active) return
              clearDeferredSongConfig(songId)
              setPlaying(snapshot.track, audible)
            }).catch(async () => {
              if (!active) return
              clearDeferredSongConfig(songId)
              await invoke('audio_sample_set_song', { request: songRequest }).catch(() => {})
              setError(true)
              setPlaying(false)
            })
          } else {
            void invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', {
              channel: audible ? 'track' : 'track_silent',
            })
              .then((snapshot) => setPlaying(snapshot.track, audible))
              .catch(() => { setError(true); setPlaying(false) })
          }
        }
      }
    }).catch(() => {
      if (active) {
        clearDeferredSongConfig(songId)
        pendingAutoPlayRef.current = null
        if (deferredConfig) {
          void invoke('audio_sample_set_song', { request: songRequest }).catch(() => {})
        }
        setError(true)
      }
    })
    return () => {
      active = false
    }
  }, [
    firstSectionOffsetBeats,
    setError,
    hasSong,
    keyLevel,
    nativeAudio,
    online,
    sectionCountInBeforeStart,
    songId,
    sourceKeyLevel,
    tempo,
    timeNumerator,
    timeDenominator,
    trackId,
    trackLoadKey,
    trackOffsetSamples,
    trackSampleRateHz,
    trackSections,
    trackSectionsReady,
    setPlaying,
    trackSwitch,
  ])

  const trackAvailable = Boolean(track && online)
  const trackLoading = trackAvailable && !loaded && !error

  const togglePlayback = useCallback(async (audible = true, linked = false): Promise<BrowserPlaybackSnapshot | false> => {
    if (trackSwitchRef.current || !trackAvailable || !loaded) return false
    setError(false)
    try {
      const channel = linked ? 'linked' : audible ? 'track' : 'track_silent'
      let snapshot: BrowserPlaybackSnapshot
      if (nativeAudio) {
        if (!song) return false
        snapshot = await invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', { channel })
      } else {
        if (!browserTrackConfig) return false
        snapshot = await toggleBrowserSampler(channel, browserTrackConfig)
      }
      setPlaying(snapshot.track, audible)
      return snapshot
    } catch {
      setError(true)
      setPlaying(false)
      return false
    }
  }, [browserTrackConfig, loaded, nativeAudio, setError, setPlaying, song, trackAvailable])

  const changeVolume = useCallback((nextVolume: number) => {
    setMix({ ...mix, track: nextVolume })
    if (nativeAudio) {
      void invoke('audio_sample_set_mix', { mix: { ...mix, track: nextVolume } })
        .catch(() => setError(true))
    } else {
      setBrowserSamplerMix({ ...mix, track: nextVolume })
    }
  }, [mix, nativeAudio, setError, setMix])

  const trackControlContext = useMemo<SongTrackControlContextValue>(() => ({
    available: trackAvailable,
    outlineReady: trackSectionsReady,
    hasSections: trackSections.length > 0,
    sections: trackSections,
    ready: loaded,
    playing,
    error,
    audible: trackAudible,
    volume,
    sectionCountInBeforeStart,
    togglePlayback,
    changeVolume,
  }), [
    changeVolume,
    error,
    trackSections,
    trackSectionsReady,
    loaded,
    playing,
    sectionCountInBeforeStart,
    togglePlayback,
    trackAudible,
    trackAvailable,
    volume,
  ])

  useEffect(() => {
    const registration = registerSongTrackControl()
    songTrackControlRegistrationRef.current = registration
    return () => {
      registration.unregister()
      songTrackControlRegistrationRef.current = null
    }
  }, [])

  useEffect(() => {
    songTrackControlRegistrationRef.current?.update(trackControlContext)
  }, [trackControlContext])

  const controls = (
    <div className="flex min-w-0 items-center gap-1.5" data-testid="song-track-controls">
      <Button
        type="button"
        size="sm"
        variant="outline"
        aria-label={t(playing ? 'player.track.pause' : 'player.track.play')}
        disabled={!trackAvailable || (nativeAudio && !loaded) || trackSwitch != null}
        onClick={() => void togglePlayback()}
      >
        {t(playing ? 'player.track.pause' : 'player.track.play')}
      </Button>
      {trackLoading ? (
        <span role="status" className="text-xs text-[var(--color-muted-foreground)]">
          {t('player.track.loading')}
        </span>
      ) : null}
      <input
        aria-label={t('player.track.volume')}
        type="range"
        min={0}
        max={1}
        step={0.05}
        value={volume}
        disabled={trackSwitch != null}
        onChange={(event) => void changeVolume(Number(event.currentTarget.value))}
        className="w-14 accent-[var(--color-primary)]"
      />
      {error ? (
        <span role="alert" className="text-xs text-[var(--color-danger)]">
          {t('player.track.failed')}
        </span>
      ) : null}
    </div>
  )

  if (!trackAvailable && !children && !(compact && portalTarget)) return null

  return (
    <>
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
                    aria-label={t(children ? 'player.audio.title' : 'player.track.title')}
                    title={t(
                      children
                        ? 'player.audio.title'
                        : playing ? 'player.track.pause' : 'player.track.play',
                    )}
                  >
                    <AudioLinesIcon size={PLAYER_HEADER_ICON_SIZE} className={playerHeaderIconClass} />
                  </Button>
                </PopoverTrigger>
                <PopoverContent
                  align="end"
                  forceMount
                  className="max-h-[calc(100dvh-1rem)] w-[min(21rem,calc(100vw-2rem))] overflow-y-auto p-2 data-[state=closed]:hidden"
                >
                  <SongTrackControlContext.Provider value={trackControlContext}>
                    <div className="grid gap-2">
                      <p className="px-1 text-xs font-medium text-[var(--color-muted-foreground)]">
                        {t(children ? 'player.audio.title' : 'player.track.title')}
                      </p>
                      {children ?? controls}
                    </div>
                  </SongTrackControlContext.Provider>
                </PopoverContent>
              </PopoverRoot>,
              portalTarget,
            )
          : null
      ) : (
        <SongTrackControlContext.Provider value={trackControlContext}>
          <div
            className="flex min-w-0 items-center gap-1.5 rounded-md border border-[var(--color-border)] px-1.5 py-1"
            aria-label={t('player.track.title')}
          >
            {children}
            {trackAvailable ? controls : null}
          </div>
        </SongTrackControlContext.Provider>
      )}
    </>
  )
}
