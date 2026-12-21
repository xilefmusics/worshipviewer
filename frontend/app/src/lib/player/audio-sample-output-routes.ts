import { getLocalStorage, safeGetItem, safeSetItem } from '@/lib/browser-storage'
import { readAvAudioRoute } from '@/lib/player/av-audio-route'

const BROWSER_KEY = 'browserSampleOutputRoutes'
const STORAGE_KEY = 'songAudioOutputRoutes'

export const SAMPLE_OUTPUT_TYPES = ['click', 'guide', 'track', 'pad'] as const
type SampleOutputType = typeof SAMPLE_OUTPUT_TYPES[number]
export type SampleChannels = Record<SampleOutputType, number>
type SampleOutputRoutes = SampleChannels & { deviceId: string | null }

export function readSampleOutputRoutes(browser = false): SampleOutputRoutes {
  const deviceId = browser ? null : readAvAudioRoute().deviceId
  const routes = { deviceId, click: 0, guide: 0, track: 0, pad: 0 }
  const raw = safeGetItem(browser ? BROWSER_KEY : STORAGE_KEY, getLocalStorage())
  if (!raw) return routes
  try {
    const saved = JSON.parse(raw)
    if (browser && typeof saved?.deviceId === 'string' && saved.deviceId) routes.deviceId = saved.deviceId
    for (const type of SAMPLE_OUTPUT_TYPES) {
      // Older settings stored a separate device and pair on each bus.
      const value = saved?.[type]
      const start = typeof value === 'number' ? value : value?.deviceId === deviceId ? value?.channelStart : 0
      if (Number.isSafeInteger(start) && start >= 0 && start <= 65533 && start % 2 === 0) routes[type] = start
    }
  } catch {
    return routes
  }
  return routes
}

export function writeSampleOutputRoutes({ deviceId, click, guide, track, pad }: SampleOutputRoutes, browser = false): void {
  safeSetItem(browser ? BROWSER_KEY : STORAGE_KEY, JSON.stringify({ deviceId: browser && deviceId ? deviceId : undefined, click, guide, track, pad }), getLocalStorage())
}

export function browserChannelCount(): number {
  if (typeof AudioContext === 'undefined') return 2
  try {
    const context = new AudioContext({ sampleRate: 48000 })
    const count = context.destination.maxChannelCount
    void context.close().catch(() => {})
    return Math.min(32, count || 2)
  } catch {
    return 2
  }
}
