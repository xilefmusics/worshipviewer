import { getLocalStorage, safeGetItem, safeSetItem } from '@/lib/browser-storage'

const DEVICE_KEY = 'avAudioOutputDevice'
const CHANNEL_KEY = 'avAudioOutputChannelStart'

export type AvAudioOutputDevice = {
  id: string
  name: string
  maxChannels: number
  isDefault: boolean
}

export type AvAudioRoute = { deviceId: string | null; channelStart: number }

export function readAvAudioRoute(): AvAudioRoute {
  const storage = getLocalStorage()
  const rawStart = Number(safeGetItem(CHANNEL_KEY, storage))
  return {
    deviceId: safeGetItem(DEVICE_KEY, storage),
    channelStart: Number.isInteger(rawStart) && rawStart >= 0 ? rawStart : 0,
  }
}

export function writeAvAudioRoute(route: AvAudioRoute): void {
  const storage = getLocalStorage()
  safeSetItem(DEVICE_KEY, route.deviceId ?? '', storage)
  safeSetItem(CHANNEL_KEY, String(route.channelStart), storage)
  if (typeof window !== 'undefined') window.dispatchEvent(new Event('avAudioRouteChanged'))
}
