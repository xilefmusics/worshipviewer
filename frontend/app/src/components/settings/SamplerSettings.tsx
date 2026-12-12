import { invoke, isTauri } from '@tauri-apps/api/core'
import { useEffect, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SettingsInfoTooltip } from '@/components/settings/SettingsInfoTooltip'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'

const DEFAULT_BUFFER_FRAMES = 1024
const BUFFER_FRAME_OPTIONS = [128, 256, 512, DEFAULT_BUFFER_FRAMES, 2048, 4096]

type SamplerBufferSettings = {
  savedFrames: number
  startupFrames: number
  activeFrames: number | null
}

export function SamplerSettings() {
  const { t } = useTranslation()
  const inputId = useId()
  const native = isTauri()
  const [settings, setSettings] = useState<SamplerBufferSettings | null>(null)
  const [saving, setSaving] = useState(false)
  const [loadFailed, setLoadFailed] = useState(false)
  const [saveFailed, setSaveFailed] = useState(false)

  useEffect(() => {
    if (!native || saving) return
    let cancelled = false
    let timer: number | undefined

    async function refresh() {
      try {
        const next = await invoke<SamplerBufferSettings>('audio_sample_buffer_settings')
        if (cancelled) return
        setSettings(next)
        setLoadFailed(false)
        if (next.activeFrames === null) timer = window.setTimeout(() => void refresh(), 3000)
      } catch {
        if (!cancelled) setLoadFailed(true)
      }
    }

    void refresh()
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [native, saving])

  async function save(frames: number) {
    if (!native || !settings || saving) return
    setSaving(true)
    setSaveFailed(false)
    try {
      const next = await invoke<SamplerBufferSettings>('audio_sample_set_buffer_frames', { frames })
      setSettings(next)
    } catch {
      setSaveFailed(true)
    } finally {
      setSaving(false)
    }
  }

  const restartRequired = settings && settings.savedFrames !== settings.startupFrames
  const fallback = settings && settings.activeFrames !== null && settings.activeFrames !== settings.startupFrames

  return (
    <Card>
      <CardHeader className="p-4 pb-3">
        <div className="flex items-center gap-2">
          <CardTitle className="text-base">{t('settings.sampler.title')}</CardTitle>
          {!native && <SettingsInfoTooltip text={t('settings.sampler.desktopOnly')} />}
        </div>
      </CardHeader>
      <CardContent className="flex flex-col gap-1.5 p-4 pt-0 text-sm">
        <label htmlFor={inputId}>{t('settings.sampler.bufferSize')}</label>
        <select
          id={inputId}
          className="w-full rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] p-2 text-[var(--color-foreground)] disabled:cursor-not-allowed disabled:opacity-55"
          value={settings?.savedFrames ?? DEFAULT_BUFFER_FRAMES}
          disabled={!native || !settings || saving}
          onChange={(event) => void save(Number(event.target.value))}
        >
          {BUFFER_FRAME_OPTIONS.map((frames) => <option key={frames} value={frames}>{frames}</option>)}
        </select>
        {native && !settings && !loadFailed && <p role="status">{t('settings.sampler.loading')}</p>}
        {loadFailed && <p role="alert">{t('settings.sampler.unavailable')}</p>}
        {saveFailed && <p role="alert">{t('settings.sampler.saveFailed')}</p>}
        {restartRequired && <p role="status">{t('settings.sampler.restartRequired')}</p>}
        {fallback && (
          <p role="status">
            {t('settings.sampler.bufferFallback', { requested: settings.startupFrames, active: settings.activeFrames })}
          </p>
        )}
      </CardContent>
    </Card>
  )
}
