import { invoke, isTauri } from '@tauri-apps/api/core'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { browserOutputPicker, browserOutputs, sinkChannelCount, supportsBrowserOutputs } from '@/lib/player/browser-audio-devices'
import { setBrowserOutputRoutes } from '@/lib/player/browser-sampler'
import { Card, CardContent } from '@/components/ui/card'
import { readAvAudioRoute, writeAvAudioRoute, type AvAudioOutputDevice } from '@/lib/player/av-audio-route'
import {
  browserChannelCount,
  readSampleOutputRoutes,
  SAMPLE_OUTPUT_TYPES,
  writeSampleOutputRoutes,
} from '@/lib/player/audio-sample-output-routes'

export function AvAudioSettings() {
  const { t } = useTranslation()
  const native = isTauri()
  const [devices, setDevices] = useState<AvAudioOutputDevice[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [route, setRoute] = useState(readAvAudioRoute)
  const [sampleRoutes, setSampleRoutes] = useState(() => readSampleOutputRoutes(!native))
  const [changing, setChanging] = useState(false)
  const canSwitch = !native && supportsBrowserOutputs()
  const picker = canSwitch ? browserOutputPicker() : undefined
  const browserId = canSwitch ? sampleRoutes.deviceId : null
  const [browserChannels, setBrowserChannels] = useState(() => native || browserId ? 2 : browserChannelCount())
  const [outputs, setOutputs] = useState<MediaDeviceInfo[]>([])
  const [picked, setPicked] = useState<MediaDeviceInfo>()
  const [refreshKey, setRefreshKey] = useState(0)

  useEffect(() => {
    if (native) return
    let mounted = true
    const refresh = () => {
      if (!browserId) setBrowserChannels(browserChannelCount())
      setRefreshKey(key => key + 1)
    }
    void browserOutputs().then(list => {
      if (mounted) setOutputs(list)
    }).catch(reason => { if (mounted) setError(String(reason)) })
    if (browserId) {
      void sinkChannelCount(browserId).then(count => {
        if (mounted) setBrowserChannels(count)
      }).catch(reason => {
        if (mounted) { setBrowserChannels(2); setError(String(reason)) }
      })
    }
    navigator.mediaDevices?.addEventListener?.('devicechange', refresh)
    return () => {
      mounted = false
      navigator.mediaDevices?.removeEventListener?.('devicechange', refresh)
    }
  }, [native, browserId, refreshKey])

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

  const listed = picked && picked.deviceId === browserId && !outputs.some(d => d.deviceId === browserId)
    ? [...outputs, picked] : outputs
  const outputDevices = native ? devices : [{
    id: 'browser',
    name: t('settings.playerRoles.output.audioBrowser'),
    maxChannels: browserChannels,
    isDefault: true,
  }, ...listed.map((d, index) => ({
    id: d.deviceId,
    name: d.label || t('settings.playerRoles.output.audioUnnamed', { number: index + 1 }),
    maxChannels: browserChannels,
    isDefault: false,
  }))]
  const deviceId = native ? route.deviceId : browserId
  const device = outputDevices?.find((item) => deviceId ? item.id === deviceId : item.isDefault)
  const pairCount = Math.max(1, Math.floor((device?.maxChannels ?? 2) / 2))
  const pairs = Array.from({ length: pairCount }, (_, pair) => pair * 2)

  async function requestOutputs() {
    setChanging(true)
    try {
      if (picker) {
        const selected = await picker()
        setPicked(selected)
        await updateSamples({ ...sampleRoutes, deviceId: selected.deviceId === 'default' ? null : selected.deviceId })
      } else {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
        for (const track of stream.getTracks()) track.stop()
        setRefreshKey(key => key + 1)
        setError(null)
      }
    } catch (reason) {
      if (!(reason instanceof DOMException && reason.name === 'AbortError')) setError(String(reason))
    } finally {
      setChanging(false)
    }
  }

  async function updateSamples(next: typeof sampleRoutes) {
    try {
      if (native) await invoke('audio_sample_set_output_routes', { routes: next })
      else {
        setChanging(true)
        const count = next.deviceId === browserId ? browserChannels
          : next.deviceId ? await sinkChannelCount(next.deviceId) : browserChannelCount()
        for (const type of SAMPLE_OUTPUT_TYPES) {
          if (next[type] + 2 > count) next[type] = 0
        }
        await setBrowserOutputRoutes(next)
        setBrowserChannels(count)
      }
      setSampleRoutes(next)
      writeSampleOutputRoutes(next, !native)
      if (native && next.deviceId !== route.deviceId) {
        const media = { deviceId: next.deviceId, channelStart: 0 }
        setRoute(media)
        writeAvAudioRoute(media)
      }
      setError(null)
    } catch (reason) {
      setError(String(reason))
    } finally {
      setChanging(false)
    }
  }

  return (
    <Card>
      <CardContent className="flex flex-col gap-3 p-4 text-sm">
        <p className="font-medium">{t('settings.playerRoles.output.audioOutputs.title')}</p>
        {error ? <p role="alert">{t('settings.playerRoles.output.audioDevicesError')} {error}</p> : native && !devices ? <p>{t('settings.playerRoles.output.audioDevicesLoading')}</p> : null}
        <label className="flex flex-col gap-1.5">
          <span>{t('settings.playerRoles.output.audioDevice')}</span>
          <select
            className={selectClass}
            value={device?.id ?? deviceId ?? ''}
            disabled={changing || !outputDevices?.length}
            onChange={(event) => {
              const id = event.target.value
              if (native) void updateSamples({ deviceId: id, click: 0, guide: 0, track: 0, pad: 0 })
              else void updateSamples({ ...sampleRoutes, deviceId: id === 'browser' ? null : id })
            }}>
            {outputDevices?.length === 0 && <option value="">{t('settings.playerRoles.output.audioNoDevices')}</option>}
            {deviceId && !device && (
              <option value={deviceId}>{t('settings.playerRoles.output.audioUnavailableDevice', { name: native ? deviceId : t('settings.playerRoles.output.audioSelected') })}</option>
            )}
            {outputDevices?.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}{(native || canSwitch) && item.isDefault ? ` (${t('settings.playerRoles.output.audioSystemDefault')})` : ''}
              </option>
            ))}
          </select>
        </label>
        {canSwitch && (picker || (!outputs.length && typeof navigator.mediaDevices?.getUserMedia === 'function')) && (
          <button type="button" className="self-start underline" disabled={changing} onClick={() => void requestOutputs()}>
            {t(picker ? 'settings.playerRoles.output.audioPick' : 'settings.playerRoles.output.audioPermission')}
          </button>
        )}
        {browserId && <p>{t('settings.playerRoles.output.audioMediaDefault')}</p>}
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          {(['media', ...SAMPLE_OUTPUT_TYPES] as const).map((type) => {
            const available = !native && type === 'media' ? [0] : pairs
            const start = type === 'media' ? route.channelStart : sampleRoutes[type]
            const name = t(`settings.playerRoles.output.audioOutputs.${type}`)
            return (
              <label key={type} className="flex flex-col gap-1.5">
                <span>{name}</span>
                <select
                  aria-label={type === 'media' ? t('settings.playerRoles.output.audioChannels') : t('settings.playerRoles.output.audioOutputs.channels', { output: name })}
                  className={selectClass}
                  disabled={changing}
                  value={available.includes(start) ? start : 0}
                  onChange={(event) => {
                    if (!native && type === 'media') return
                    const channelStart = Number(event.target.value)
                    if (type === 'media') {
                      const next = { ...route, channelStart }
                      setRoute(next)
                      writeAvAudioRoute(next)
                    } else {
                      void updateSamples({ ...sampleRoutes, deviceId, [type]: channelStart })
                    }
                  }}>
                  {available.map((pair) => (
                    <option key={pair} value={pair}>
                      {t('settings.playerRoles.output.audioStereoPair', { left: pair + 1, right: pair + 2 })}
                    </option>
                  ))}
                </select>
              </label>
            )
          })}
        </div>
      </CardContent>
    </Card>
  )
}

const selectClass = 'w-full rounded-md border border-[var(--color-border)] bg-[var(--color-surface)] p-2 text-[var(--color-foreground)]'
