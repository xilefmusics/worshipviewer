import { invoke, isTauri } from '@tauri-apps/api/core'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Card, CardContent } from '@/components/ui/card'
import { readAvAudioRoute, writeAvAudioRoute, type AvAudioOutputDevice } from '@/lib/player/av-audio-route'
import {
  readSampleOutputRoutes,
  SAMPLE_OUTPUT_TYPES,
  writeSampleOutputRoutes,
  type SampleOutputRoute,
  type SampleOutputType,
} from '@/lib/player/audio-sample-output-routes'

export function AvAudioSettings() {
  const { t } = useTranslation()
  const native = isTauri()
  const [devices, setDevices] = useState<AvAudioOutputDevice[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [route, setRoute] = useState(readAvAudioRoute)
  const [sampleRoutes, setSampleRoutes] = useState(readSampleOutputRoutes)

  useEffect(() => {
    if (!native) return
    let mounted = true
    const refresh = async () => {
      try {
        const available = await invoke<AvAudioOutputDevice[]>('audio_output_devices')
        if (mounted) { setDevices(available); setError(null) }
      } catch (reason) {
        if (mounted) setError(reason instanceof Error ? reason.message : String(reason))
      }
    }
    void refresh()
    const timer = window.setInterval(() => void refresh(), 3000)
    return () => { mounted = false; window.clearInterval(timer) }
  }, [native])

  const outputDevices = native ? devices : [{
    id: 'browser',
    name: t('settings.playerRoles.output.audioBrowser'),
    maxChannels: 2,
    isDefault: true,
  }]
  const devicesUnavailable = !outputDevices || outputDevices.length === 0

  function update(next: typeof route) {
    setRoute(next)
    writeAvAudioRoute(next)
  }

  function updateSampleRoute(type: SampleOutputType, next: SampleOutputRoute) {
    const updated = { ...sampleRoutes, [type]: next }
    setSampleRoutes(updated)
    writeSampleOutputRoutes(updated)
    if (native) void invoke('audio_sample_set_output_routes', { routes: updated }).catch(() => {})
  }

  const outputRows: { key: string; name: string; route: SampleOutputRoute; onChange: (route: SampleOutputRoute) => void }[] = [
    {
      key: 'media',
      name: t('settings.playerRoles.output.audioOutputs.media'),
      route,
      onChange: update,
    },
    ...SAMPLE_OUTPUT_TYPES.map((type) => ({
      key: type,
      name: t(`settings.playerRoles.output.audioOutputs.${type}`),
      route: sampleRoutes[type],
      onChange: (next: SampleOutputRoute) => updateSampleRoute(type, next),
    })),
  ]

  return (
    <Card>
      <CardContent className="flex flex-col gap-3 p-4 text-sm">
        <p className="font-medium">{t('settings.playerRoles.output.audioOutputs.title')}</p>
        {native && (error ? <p role="alert">{t('settings.playerRoles.output.audioDevicesError')} {error}</p> : !devices ? <p>{t('settings.playerRoles.output.audioDevicesLoading')}</p> : null)}
        {outputRows.map(({ key, name, route: outputRoute, onChange }) => {
          const deviceId = native ? outputRoute.deviceId : null
          const channelStart = native ? outputRoute.channelStart : 0
          const outputDevice = deviceId
            ? outputDevices?.find((device) => device.id === deviceId)
            : outputDevices?.find((device) => device.isDefault)
          const outputPairCount = Math.max(1, outputDevice ? Math.floor(outputDevice.maxChannels / 2) : 1)
          const outputChannelStart = channelStart < 0 || channelStart + 1 >= (outputDevice?.maxChannels ?? 2)
            ? 0
            : channelStart
          const interfaceLabel = t('settings.playerRoles.output.audioOutputs.device', { output: name })
          const channelsLabel = t('settings.playerRoles.output.audioOutputs.channels', { output: name })
          const isMedia = key === 'media'
          return (
            <div key={key} className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <label className="flex flex-col gap-1.5">
                <span>{interfaceLabel}</span>
                <select
                  aria-label={isMedia ? t('settings.playerRoles.output.audioDevice') : interfaceLabel}
                  className={selectClass}
                  value={outputDevice?.id ?? deviceId ?? ''}
                  disabled={devicesUnavailable}
                  onChange={(event) => {
                    if (native) onChange({ deviceId: event.target.value || null, channelStart: 0 })
                  }}>
                  {outputDevices?.length === 0 ? <option value="">{t('settings.playerRoles.output.audioNoDevices')}</option> : null}
                  {deviceId && !outputDevice ? (
                    <option value={deviceId}>
                      {t('settings.playerRoles.output.audioUnavailableDevice', { name: deviceId })}
                    </option>
                  ) : null}
                  {outputDevices?.map((device) => (
                    <option key={device.id} value={device.id}>
                      {device.name}{native && device.isDefault ? ` (${t('settings.playerRoles.output.audioSystemDefault')})` : ''}
                    </option>
                  ))}
                </select>
              </label>
              <label className="flex flex-col gap-1.5">
                <span>{channelsLabel}</span>
                <select
                  aria-label={isMedia ? t('settings.playerRoles.output.audioChannels') : channelsLabel}
                  className={selectClass}
                  value={outputChannelStart}
                  disabled={!isMedia && devicesUnavailable}
                  onChange={(event) => {
                    if (native) onChange({ ...outputRoute, channelStart: Number(event.target.value) })
                  }}>
                  {Array.from({ length: outputPairCount }, (_, pair) => pair * 2).map((start) => (
                    <option key={start} value={start}>
                      {t('settings.playerRoles.output.audioStereoPair', { left: start + 1, right: start + 2 })}
                    </option>
                  ))}
                </select>
              </label>
            </div>
          )
        })}
      </CardContent>
    </Card>
  )
}

const selectClass = 'w-full rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] p-2 text-[var(--color-foreground)]'
