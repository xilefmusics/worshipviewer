import { invoke, isTauri } from '@tauri-apps/api/core'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Card, CardContent } from '@/components/ui/card'
import { readAvAudioRoute, writeAvAudioRoute, type AvAudioOutputDevice } from '@/lib/player/av-audio-route'

export function AvAudioSettings() {
  const { t } = useTranslation()
  const native = isTauri()
  const [devices, setDevices] = useState<AvAudioOutputDevice[] | null>(null)
  const [error, setError] = useState(false)
  const [route, setRoute] = useState(readAvAudioRoute)

  useEffect(() => {
    if (!native) return
    let mounted = true
    const refresh = async () => {
      try {
        const available = await invoke<AvAudioOutputDevice[]>('audio_output_devices')
        if (mounted) { setDevices(available); setError(false) }
      } catch {
        if (mounted) setError(true)
      }
    }
    void refresh()
    const timer = window.setInterval(() => void refresh(), 3000)
    return () => { mounted = false; window.clearInterval(timer) }
  }, [native])

  const selected = devices?.find((device) => device.id === route.deviceId) ?? (route.deviceId ? undefined : devices?.find((device) => device.isDefault))
  const pairCount = Math.max(1, selected ? Math.floor(selected.maxChannels / 2) : 1)
  const channelStart = route.channelStart < 0 || route.channelStart + 1 >= (selected?.maxChannels ?? 2) ? 0 : route.channelStart

  function update(next: typeof route) {
    setRoute(next)
    writeAvAudioRoute(next)
  }

  return (
    <Card>
      <CardContent className="flex flex-col gap-3 p-4 text-sm">
        {!native ? (
          <label className="flex flex-col gap-1.5">
            <span>{t('settings.playerRoles.output.audioDevice')}</span>
            <select aria-label={t('settings.playerRoles.output.audioDevice')} className={selectClass} value="browser" onChange={() => undefined}>
              <option value="browser">{t('settings.playerRoles.output.audioBrowser')}</option>
            </select>
          </label>
        ) : error ? <p role="alert">{t('settings.playerRoles.output.audioDevicesError')}</p> : !devices ? <p>{t('settings.playerRoles.output.audioDevicesLoading')}</p> : (
          <label className="flex flex-col gap-1.5">
            <span>{t('settings.playerRoles.output.audioDevice')}</span>
            <select aria-label={t('settings.playerRoles.output.audioDevice')} className={selectClass}
              value={selected?.id ?? route.deviceId ?? ''} disabled={devices.length === 0}
              onChange={(event) => update({ deviceId: event.target.value || null, channelStart: 0 })}>
              {devices.length === 0 ? <option value="">{t('settings.playerRoles.output.audioNoDevices')}</option> : null}
              {route.deviceId && !selected ? <option value={route.deviceId}>{t('settings.playerRoles.output.audioUnavailableDevice', { name: route.deviceId })}</option> : null}
              {devices.map((device) => <option key={device.id} value={device.id}>{device.name}{device.isDefault ? ` (${t('settings.playerRoles.output.audioSystemDefault')})` : ''}</option>)}
            </select>
          </label>
        )}
        <label className="flex flex-col gap-1.5">
          <span>{t('settings.playerRoles.output.audioChannels')}</span>
          <select aria-label={t('settings.playerRoles.output.audioChannels')} className={selectClass}
            value={channelStart}
            onChange={(event) => update({ ...route, channelStart: Number(event.target.value) })}>
            {Array.from({ length: native ? pairCount : 1 }, (_, pair) => pair * 2).map((start) => (
              <option key={start} value={start}>{t('settings.playerRoles.output.audioStereoPair', { left: start + 1, right: start + 2 })}</option>
            ))}
          </select>
        </label>
      </CardContent>
    </Card>
  )
}

const selectClass = 'w-full rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] p-2 text-[var(--color-foreground)]'
