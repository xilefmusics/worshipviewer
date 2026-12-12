import { getLocalStorage, safeGetItem, safeSetItem } from '@/lib/browser-storage'

const STORAGE_KEY = 'songAudioOutputRoutes'
const LEGACY_DEVICE_KEY = 'avAudioOutputDevice'

export const SAMPLE_OUTPUT_TYPES = ['click', 'pad', 'guide', 'track'] as const

export type SampleOutputType = typeof SAMPLE_OUTPUT_TYPES[number]
export type SampleOutputRoute = { deviceId: string | null; channelStart: number }
export type SampleOutputRoutes = Record<SampleOutputType, SampleOutputRoute>

export const DEFAULT_SAMPLE_OUTPUT_ROUTES: SampleOutputRoutes = {
  click: { deviceId: null, channelStart: 0 },
  pad: { deviceId: null, channelStart: 0 },
  guide: { deviceId: null, channelStart: 0 },
  track: { deviceId: null, channelStart: 0 },
}

export function readSampleOutputRoutes(): SampleOutputRoutes {
  const storage = getLocalStorage()
  const raw = safeGetItem(STORAGE_KEY, storage)
  if (!raw) {
    const deviceId = safeGetItem(LEGACY_DEVICE_KEY, storage)
    return Object.fromEntries(SAMPLE_OUTPUT_TYPES.map((type) => [type, {
      deviceId: deviceId || null,
      channelStart: 0,
    }])) as SampleOutputRoutes
  }
  try {
    const value = JSON.parse(raw) as Partial<Record<SampleOutputType, Partial<SampleOutputRoute>>>
    return Object.fromEntries(SAMPLE_OUTPUT_TYPES.map((type) => {
      const route = value[type]
      const channelStart = route?.channelStart
      return [type, {
        deviceId: typeof route?.deviceId === 'string' && route.deviceId.length > 0 ? route.deviceId : null,
        channelStart: typeof channelStart === 'number' && Number.isInteger(channelStart) && channelStart >= 0
          ? channelStart
          : 0,
      }]
    })) as SampleOutputRoutes
  } catch {
    return DEFAULT_SAMPLE_OUTPUT_ROUTES
  }
}

export function writeSampleOutputRoutes(routes: SampleOutputRoutes): void {
  safeSetItem(STORAGE_KEY, JSON.stringify(routes), getLocalStorage())
}
