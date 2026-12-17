import { invoke, isTauri } from '@tauri-apps/api/core'
import { createPortal } from 'react-dom'
import { useContext, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { components } from '@/api/schema'
import { Button } from '@/components/ui/button'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { useAudioMixSettings } from '@/lib/player/audio-mix-settings'
import { PAD_PRESET_IDS, padPresetIndex, useAudioSampleSettings } from '@/lib/player/audio-sample-settings'
import { readSampleOutputRoutes } from '@/lib/player/audio-sample-output-routes'
import { prepareNativeSampler } from '@/lib/player/native-sampler'
import { samplerKeyLevelFromKey, samplerKeyLevelFromSongData } from '@/lib/player/sampler-key'
import {
  configureBrowserSampler,
  getBrowserSamplerPlayback,
  prepareBrowserSampler,
  retainBrowserSampler,
  setBrowserSamplerClickMode,
  setBrowserSamplerMix,
  setBrowserSamplerPad,
  setBrowserSamplerPadAttack,
  setBrowserSamplerPadBrightness,
  setBrowserSamplerPadRelease,
  toggleBrowserSampler,
} from '@/lib/player/browser-sampler'
import type { BrowserPlaybackSnapshot } from '@/lib/player/browser-sampler'
import {
  SongTrackControlContext,
  shouldDeferSongConfig,
  waitForSongTrackSwitch,
} from '@/components/player/song-track-control-context'

type TrackGuideMode = 'guide' | 'track' | 'both'
type NativePreparation = { status: 'preparing' | 'ready' } | { status: 'failed'; reason: string }

type Song = components['schemas']['Song']

export function SongSampleControls({
  song,
  soundingKey,
  tempoBpm,
  online = true,
  compact = false,
  sectioned = false,
  portalTarget = null,
}: {
  song: Song
  soundingKey?: string | null
  tempoBpm?: number
  online?: boolean
  compact?: boolean
  sectioned?: boolean
  portalTarget?: HTMLElement | null
}) {
  const { t } = useTranslation()
  const nativeAudio = isTauri()
  const { mix, setMix } = useAudioMixSettings()
  const { settings: sampleSettings, update: updateSampleSettings } = useAudioSampleSettings()
  const [playback, setPlayback] = useState<BrowserPlaybackSnapshot>(() => getBrowserSamplerPlayback())
  const [error, setError] = useState(false)
  const [browserReady, setBrowserReady] = useState(false)
  const [nativePreparation, setNativePreparation] = useState<NativePreparation>({ status: 'preparing' })
  const [prepareAttempt, setPrepareAttempt] = useState(0)
  const trackControls = useContext(SongTrackControlContext)
  const sectionTimeline = Boolean(
    trackControls?.outlineReady &&
    trackControls.hasSections,
  )
  const [trackGuideMode, setTrackGuideMode] = useState<TrackGuideMode>(
    () => trackControls?.available && trackControls.ready ? 'both' : 'guide',
  )

  const bpm = Math.max(20, Math.min(400, tempoBpm ?? song.data.tempo ?? 120))
  const meterNumerator = song.data.time?.length === 2 ? song.data.time[0] : 4
  const meterDenominator = song.data.time?.length === 2 ? song.data.time[1] : 4
  const keyLevel = samplerKeyLevelFromKey(soundingKey) ??
    samplerKeyLevelFromSongData(song.data as Record<string, unknown>)
  const padIndex = padPresetIndex(sampleSettings.pad)
  const samplesReady = nativeAudio ? nativePreparation.status === 'ready' : browserReady

  useEffect(() => {
    if (!nativeAudio || !online) return
    let active = true
    const time = [Number(meterNumerator), Number(meterDenominator)]
    const configure = async () => {
      if (!shouldDeferSongConfig(song.id)) {
        await waitForSongTrackSwitch()
        if (!active) return
        if (!shouldDeferSongConfig(song.id)) {
          await invoke('audio_sample_set_output_routes', { routes: readSampleOutputRoutes() })
          if (!active) return
          await invoke('audio_sample_set_song', {
            request: {
              songId: song.id,
              tempo: bpm,
              time,
              keyLevel,
              sections: trackControls?.sections ?? [],
            },
          })
        }
      }
      await prepareNativeSampler()
      if (active) setNativePreparation({ status: 'ready' })
    }
    void configure().catch((error: unknown) => {
      if (!active) return
      const reason = error instanceof Error ? error.message : String(error)
      setNativePreparation({ status: 'failed', reason })
    })
    return () => { active = false }
  }, [
    bpm,
    keyLevel,
    meterDenominator,
    meterNumerator,
    nativeAudio,
    online,
    prepareAttempt,
    song.id,
    trackControls?.sections,
  ])

  useEffect(() => {
    if (nativeAudio || !online) return
    let active = true
    const release = retainBrowserSampler()
    void prepareBrowserSampler().then(() => {
      if (active) setBrowserReady(true)
    }).catch(() => {
      if (active) setError(true)
    })
    return () => {
      active = false
      release()
    }
  }, [nativeAudio, online])

  useEffect(() => {
    if (nativeAudio || !online) return
    if (shouldDeferSongConfig(song.id)) return
    let active = true
    void waitForSongTrackSwitch().then(() => {
      if (!active || shouldDeferSongConfig(song.id)) return
      configureBrowserSampler({
        songId: song.id,
        bpm,
        numerator: Number(meterNumerator),
        denominator: Number(meterDenominator),
        keyLevel,
        sections: trackControls?.sections ?? [],
      })
    }).catch(() => setError(true))
    return () => { active = false }
  }, [
    bpm,
    keyLevel,
    meterDenominator,
    meterNumerator,
    nativeAudio,
    online,
    song.id,
    trackControls?.sections,
  ])

  useEffect(() => {
    if (nativeAudio) {
      if (online) void invoke('audio_sample_set_mix', { mix }).catch(() => {})
      return
    }
    if (online) setBrowserSamplerMix(mix)
  }, [mix, nativeAudio, online])

  useEffect(() => {
    if (!online) return
    if (nativeAudio) {
      void invoke('audio_sample_set_pad', { index: padIndex }).catch(() => setError(true))
    } else if (browserReady) {
      void setBrowserSamplerPad(padIndex).catch(() => setError(true))
    }
  }, [browserReady, nativeAudio, online, padIndex])

  useEffect(() => {
    if (!online) return
    if (nativeAudio) {
      void invoke('audio_sample_set_pad_brightness', { brightness: sampleSettings.brightness })
        .catch(() => setError(true))
    } else {
      setBrowserSamplerPadBrightness(sampleSettings.brightness)
    }
  }, [nativeAudio, online, sampleSettings.brightness])

  useEffect(() => {
    if (!online) return
    if (nativeAudio) {
      void invoke('audio_sample_set_pad_attack', { milliseconds: sampleSettings.attack })
        .catch(() => setError(true))
    } else {
      setBrowserSamplerPadAttack(sampleSettings.attack)
    }
  }, [nativeAudio, online, sampleSettings.attack])

  useEffect(() => {
    if (!online) return
    if (nativeAudio) {
      void invoke('audio_sample_set_pad_release', { milliseconds: sampleSettings.release })
        .catch(() => setError(true))
    } else {
      setBrowserSamplerPadRelease(sampleSettings.release)
    }
  }, [nativeAudio, online, sampleSettings.release])

  useEffect(() => {
    if (!online) return
    if (nativeAudio) {
      void invoke('audio_sample_set_click_mode', { mode: sampleSettings.clickMode })
        .catch(() => setError(true))
    } else {
      setBrowserSamplerClickMode(sampleSettings.clickMode)
    }
  }, [nativeAudio, online, sampleSettings.clickMode])

  useEffect(() => {
    if (!online || !samplesReady) return
    const refresh = () => {
      if (!nativeAudio) {
        setPlayback(getBrowserSamplerPlayback())
        return
      }
      void invoke<BrowserPlaybackSnapshot>('audio_sample_state').then(setPlayback).catch(() => {})
    }
    refresh()
    const timer = window.setInterval(refresh, 400)
    return () => window.clearInterval(timer)
  }, [nativeAudio, online, samplesReady])

  const toggle = async (
    channel: 'click' | 'guide' | 'guide_section' | 'pad',
  ): Promise<boolean> => {
    setError(false)
    try {
      const startingGuide = channel === 'guide' && !playback.guide
      const samplerChannel = startingGuide && sectionTimeline
        ? 'guide_section'
        : channel
      let next: BrowserPlaybackSnapshot
      if (nativeAudio) {
        next = await invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', {
          channel: samplerChannel,
        })
      } else {
        next = await toggleBrowserSampler(samplerChannel)
      }
      setPlayback(next)

      return true
    } catch {
      setError(true)
      return false
    }
  }

  const labels: Record<'click' | 'guide' | 'pad', string> = {
    click: t(playback.click ? 'player.samples.clickStop' : 'player.samples.clickStart'),
    guide: t(playback.guide ? 'player.samples.guideStop' : 'player.samples.guideStart'),
    pad: t(playback.pad ? 'player.samples.padStop' : 'player.samples.padStart'),
  }

  const trackPlaying = trackControls?.playing ?? playback.track
  const trackLoading = Boolean(
    trackControls?.available && !trackControls.ready && !trackControls.error,
  )
  const desiredGuide = trackGuideMode !== 'track'
  const desiredTrack = trackGuideMode !== 'guide'
  const desiredTrackAudible = trackGuideMode !== 'guide'
  const selectedPlaying = playback.guide === desiredGuide &&
    trackPlaying === desiredTrack &&
    (!desiredTrack || (trackControls?.audible ?? true) === desiredTrackAudible)
  const selectedModeReady = trackGuideMode === 'guide'
    ? true
    : Boolean(trackControls?.available && trackControls.ready)

  const toggleTrackGuide = async () => {
    if (!nativeAudio && trackGuideMode === 'both' && trackControls) {
      setError(!await trackControls.togglePlayback(true, true))
      setPlayback(getBrowserSamplerPlayback())
      return
    }
    const shouldPlay = !selectedPlaying
    const wantsGuide = shouldPlay && trackGuideMode !== 'track'
    const wantsTrack = shouldPlay && trackGuideMode !== 'guide'
    const wantsAudibleTrack = shouldPlay && trackGuideMode !== 'guide'
    let guideIsPlaying = playback.guide
    let trackIsPlaying = trackPlaying
    const trackIsAudible = trackControls?.audible ?? true

    const setGuidePlaying = async (enabled: boolean): Promise<boolean> => {
      if (guideIsPlaying === enabled) return true
      const channel = enabled && (sectionTimeline || (trackIsPlaying && trackControls?.sectionCountInBeforeStart))
        ? 'guide_section'
        : 'guide'
      const succeeded = await toggle(channel)
      if (succeeded) guideIsPlaying = enabled
      return succeeded
    }

    const startingGuide = wantsGuide && !guideIsPlaying
    let startedTrackBeforeGuide = false
    if (startingGuide && wantsTrack && !trackIsPlaying && trackControls) {
      if (!await trackControls.togglePlayback(wantsAudibleTrack)) return
      trackIsPlaying = true
      startedTrackBeforeGuide = true
    }
    if (startingGuide && !await setGuidePlaying(true)) {
      if (startedTrackBeforeGuide) await trackControls?.togglePlayback(wantsAudibleTrack)
      return
    }
    if (!wantsGuide && guideIsPlaying && !await setGuidePlaying(false)) return

    if (trackControls && trackIsPlaying && (
      !wantsTrack || trackIsAudible !== wantsAudibleTrack
    )) {
      if (!await trackControls.togglePlayback(trackIsAudible)) return
      trackIsPlaying = false
    }
    if (trackControls && wantsTrack && !trackIsPlaying) {
      if (!await trackControls.togglePlayback(wantsAudibleTrack) && startingGuide) {
        await setGuidePlaying(false)
      }
    }

  }

  const changeVolume = (channel: 'click' | 'track' | 'guide' | 'pad', volume: number) => {
    const nextMix = { ...mix, [channel]: volume }
    setMix(nextMix)
    if (nativeAudio) {
      void invoke('audio_sample_set_mix', { mix: nextMix }).catch(() => setError(true))
    } else {
      setBrowserSamplerMix(nextMix)
    }
  }

  const volumeSlider = (channel: 'click' | 'track' | 'guide' | 'pad', visibleLabel?: string) => {
    const label = t(`settings.playerRoles.output.audioVolume.${channel}`)
    return (
      <label key={channel} className="grid grid-cols-[auto_1fr_auto] items-center gap-2 text-xs text-[var(--color-muted-foreground)]">
        <span>{visibleLabel ?? label}</span>
        <input
          aria-label={label}
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={mix[channel]}
          onChange={(event) => changeVolume(channel, Number(event.currentTarget.value))}
          className="w-full accent-[var(--color-primary)]"
        />
        <span className="w-8 text-right tabular-nums">{Math.round(mix[channel] * 100)}%</span>
      </label>
    )
  }

  const sectionButton = (
    channel: 'click' | 'pad',
    label: string,
  ) => (
    <Button
      type="button"
      size="sm"
      className="w-full justify-between"
      variant={playback[channel] ? 'default' : 'outline'}
      aria-label={label}
      aria-pressed={playback[channel]}
      disabled={!online || !samplesReady}
      onClick={() => void toggle(channel)}
    >
      <span>{t(playback[channel] ? 'player.audio.stop' : 'player.audio.start')}</span>
      <span aria-hidden="true">{playback[channel] ? 'Ⅱ' : '▶'}</span>
    </Button>
  )

  const preparationStatus = nativeAudio && online && (
    nativePreparation.status === 'preparing' ? (
      <span role="status" className="text-xs text-[var(--color-muted-foreground)]">
        {t('player.samples.preparing')}
      </span>
    ) : nativePreparation.status === 'failed' ? (
      <div className="flex items-center gap-2">
        <span role="alert" className="text-xs">
          {t('player.samples.prepareFailed')} {nativePreparation.reason}
        </span>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => {
            setNativePreparation({ status: 'preparing' })
            setPrepareAttempt((attempt) => attempt + 1)
          }}
        >
          {t('player.samples.retry')}
        </Button>
      </div>
    ) : null
  )

  const sectionedControls = (
    <div className="grid gap-2" data-testid="song-sample-controls">
      <section className="grid gap-2 rounded-md border border-[var(--color-border)] p-2.5">
        <h3 className="text-xs font-medium text-[var(--color-muted-foreground)]">
          {t('player.audio.click')}
        </h3>
        <label className="grid grid-cols-[auto_1fr] items-center gap-2 text-xs text-[var(--color-muted-foreground)]">
          <span>{t('player.audio.clickMode')}</span>
          <Select
            value={sampleSettings.clickMode}
            onValueChange={(value) => updateSampleSettings({ ...sampleSettings, clickMode: value as typeof sampleSettings.clickMode })}
          >
            <SelectTrigger aria-label={t('player.audio.clickMode')} className="h-8 min-w-0 px-2 py-1 text-xs font-normal shadow-none">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {(['soft', 'hard', 'weighted'] as const).map((mode) => (
                <SelectItem key={mode} value={mode}>{t(`player.audio.clickModes.${mode}`)}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        {volumeSlider('click', t('player.audio.volume'))}
        {sectionButton('click', labels.click)}
      </section>

      <section className="grid gap-2 rounded-md border border-[var(--color-border)] p-2.5">
        <h3 className="text-xs font-medium text-[var(--color-muted-foreground)]">
          {t('player.audio.pad')}
        </h3>
        <label className="grid grid-cols-[auto_1fr] items-center gap-2 text-xs text-[var(--color-muted-foreground)]">
          <span>{t('player.audio.padSound')}</span>
          <Select
            value={sampleSettings.pad}
            onValueChange={(value) => updateSampleSettings({ ...sampleSettings, pad: value as (typeof PAD_PRESET_IDS)[number] })}
          >
            <SelectTrigger aria-label={t('player.audio.padSound')} className="h-8 min-w-0 px-2 py-1 text-xs font-normal shadow-none">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {PAD_PRESET_IDS.map((pad) => (
                <SelectItem key={pad} value={pad}>{t(`player.audio.padOptions.${pad}`)}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        {volumeSlider('pad', t('player.audio.volume'))}
        <label className="grid grid-cols-[auto_1fr_auto] items-center gap-2 text-xs text-[var(--color-muted-foreground)]">
          <span>{t('player.audio.brightness')}</span>
          <input
            aria-label={t('player.audio.brightness')}
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={sampleSettings.brightness}
            onChange={(event) => updateSampleSettings({
              ...sampleSettings,
              brightness: Number(event.currentTarget.value),
            })}
            className="w-full accent-[var(--color-primary)]"
          />
          <span className="w-8 text-right tabular-nums">{Math.round(sampleSettings.brightness * 100)}%</span>
        </label>
        {(['attack', 'release'] as const).map((envelope) => (
          <label key={envelope} className="grid grid-cols-[auto_1fr_auto] items-center gap-2 text-xs text-[var(--color-muted-foreground)]">
            <span>{t(`player.audio.${envelope}`)}</span>
            <input
              aria-label={t(`player.audio.${envelope}`)}
              type="range"
              min={0}
              max={10000}
              step={1}
              value={sampleSettings[envelope]}
              onChange={(event) => updateSampleSettings({
                ...sampleSettings,
                [envelope]: Number(event.currentTarget.value),
              })}
              className="w-full accent-[var(--color-primary)]"
            />
            <span className="w-8 text-right tabular-nums">
              {(sampleSettings[envelope] / 1000).toFixed(1)}s
            </span>
          </label>
        ))}
        {sectionButton('pad', labels.pad)}
      </section>

      <section className="grid gap-2 rounded-md border border-[var(--color-border)] p-2.5">
        <h3 className="text-xs font-medium text-[var(--color-muted-foreground)]">
          {t('player.audio.trackGuide')}
        </h3>
        {trackLoading ? (
          <span role="status" className="text-xs text-[var(--color-muted-foreground)]">
            {t('player.track.loading')}
          </span>
        ) : null}
        <label className="grid grid-cols-[auto_1fr] items-center gap-2 text-xs text-[var(--color-muted-foreground)]">
          <span>{t('player.audio.modeLabel')}</span>
          <Select
            value={trackGuideMode}
            onValueChange={(value) => setTrackGuideMode(value as TrackGuideMode)}
          >
            <SelectTrigger aria-label={t('player.audio.mode')} className="h-8 min-w-0 px-2 py-1 text-xs font-normal shadow-none">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {(['guide', 'track', 'both'] as const).map((mode) => (
                <SelectItem key={mode} value={mode} disabled={mode !== 'guide' && !trackControls?.available}>
                  {t(`player.audio.modeOptions.${mode}`)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        {volumeSlider('track')}
        {volumeSlider('guide')}
        <Button
          type="button"
          size="sm"
          className="w-full justify-between"
          variant={selectedPlaying ? 'default' : 'outline'}
          aria-label={t(`player.audio.${trackGuideMode}${selectedPlaying ? 'Stop' : 'Start'}`)}
          aria-pressed={selectedPlaying}
          disabled={!online || !samplesReady || !selectedModeReady}
          onClick={() => void toggleTrackGuide()}
        >
          <span>{t(selectedPlaying ? 'player.audio.stop' : 'player.audio.start')}</span>
          <span aria-hidden="true">{selectedPlaying ? 'Ⅱ' : '▶'}</span>
        </Button>
      </section>
      {preparationStatus}
      {error ? <span role="alert" className="sr-only">{t('player.samples.failed')}</span> : null}
      {trackControls?.error ? (
        <span role="alert" className="text-xs text-[var(--color-danger)]">
          {t('player.track.failed')}
        </span>
      ) : null}
    </div>
  )

  const controls = (
    <div className="flex min-w-0 items-center gap-1" data-testid="song-sample-controls">
      {(['click', 'guide', 'pad'] as const).map((channel) => (
        <Button
          key={channel}
          type="button"
          size={compact ? 'icon' : 'sm'}
          variant={playback[channel] ? 'default' : 'outline'}
          aria-label={labels[channel]}
          title={labels[channel]}
          disabled={
            !online
            || !samplesReady
            || (channel === 'guide' && trackControls?.available && !trackControls.ready)
          }
          onClick={() => void toggle(channel)}
        >
          {compact ? ({ click: '♩', guide: '♫', pad: '◉' }[channel]) : labels[channel]}
        </Button>
      ))}
      {preparationStatus}
      {error ? <span role="alert" className="sr-only">{t('player.samples.failed')}</span> : null}
    </div>
  )

  if (sectioned) return sectionedControls
  return compact && portalTarget ? createPortal(controls, portalTarget) : controls
}
