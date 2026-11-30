import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { convertFileSrc, invoke, isTauri } = vi.hoisted(() => ({
  convertFileSrc: vi.fn((path: string) => `asset://localhost/${path}`),
  invoke: vi.fn(),
  isTauri: vi.fn(() => true),
}))

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc, invoke, isTauri }))

import {
  cacheOfflineMediaItem,
  getOfflineMediaAssetPath,
  isOfflineMediaItemCached,
  nativeMediaAssetUrl,
  removeOfflineMediaItem,
} from '@/lib/native-media-cache'

const STORAGE_KEY = 'worshipviewer.native-media-cache.v1'
const storage = new Map<string, string>()
const localStorageMock = {
  getItem: vi.fn((key: string) => storage.get(key) ?? null),
  setItem: vi.fn((key: string, value: string) => storage.set(key, String(value))),
  removeItem: vi.fn((key: string) => storage.delete(key)),
  clear: vi.fn(() => storage.clear()),
}

beforeEach(() => {
  storage.clear()
  vi.stubGlobal('localStorage', localStorageMock)
  vi.clearAllMocks()
  isTauri.mockReturnValue(true)
})

afterEach(() => vi.unstubAllGlobals())

describe('native media cache', () => {
  it('indexes cached asset paths by asset id and plays them through Tauri asset URLs', async () => {
    invoke
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce('/app/media-cache/asset-one.mp4')
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce('/app/media-cache/asset-two.mp4')

    await cacheOfflineMediaItem('media-1', ['asset-one', 'asset-two', 'asset-one'])

    expect(isOfflineMediaItemCached('media-1', ['asset-one', 'asset-two'])).toBe(true)
    expect(getOfflineMediaAssetPath('asset-one')).toBe('/app/media-cache/asset-one.mp4')
    expect(nativeMediaAssetUrl('asset-one')).toBe('asset://localhost//app/media-cache/asset-one.mp4')
    expect(JSON.parse(localStorageMock.getItem(STORAGE_KEY) ?? '{}')).toEqual({
      version: 1,
      assets: {
        'asset-one': { path: '/app/media-cache/asset-one.mp4', mediaIds: ['media-1'] },
        'asset-two': { path: '/app/media-cache/asset-two.mp4', mediaIds: ['media-1'] },
      },
    })
  })

  it('keeps an asset file indexed while another media item still references it', async () => {
    localStorageMock.setItem(STORAGE_KEY, JSON.stringify({
      version: 1,
      assets: {
        shared: { path: '/app/media-cache/shared.mp3', mediaIds: ['media-1', 'media-2'] },
        exclusive: { path: '/app/media-cache/exclusive.png', mediaIds: ['media-1'] },
      },
    }))

    await removeOfflineMediaItem('media-1')

    expect(invoke).toHaveBeenCalledOnce()
    expect(invoke).toHaveBeenCalledWith('remove_offline_media_asset', { assetId: 'exclusive' })
    expect(JSON.parse(localStorageMock.getItem(STORAGE_KEY) ?? '{}')).toEqual({
      version: 1,
      assets: {
        shared: { path: '/app/media-cache/shared.mp3', mediaIds: ['media-2'] },
      },
    })
  })
})
