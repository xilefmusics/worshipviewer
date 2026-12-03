import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core'

import type { Media } from '@/api/media'

const STORAGE_KEY = 'worshipviewer.native-media-cache.v1'
const CHANGE_EVENT = 'worshipviewer:native-media-cache-changed'

type CachedAsset = { path: string; mediaIds: string[] }
type CacheManifest = { version: 1; assets: Record<string, CachedAsset> }

const EMPTY_MANIFEST: CacheManifest = { version: 1, assets: {} }

function readManifest(): CacheManifest {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return EMPTY_MANIFEST
    const parsed = JSON.parse(raw) as Partial<CacheManifest>
    if (parsed.version !== 1 || !parsed.assets || typeof parsed.assets !== 'object') {
      return EMPTY_MANIFEST
    }
    const assets = Object.entries(parsed.assets).reduce<Record<string, CachedAsset>>(
      (result, [assetId, entry]) => {
        if (
          !entry ||
          typeof entry.path !== 'string' ||
          !Array.isArray(entry.mediaIds) ||
          !entry.mediaIds.every((mediaId) => typeof mediaId === 'string')
        ) {
          return result
        }
        result[assetId] = { path: entry.path, mediaIds: [...new Set(entry.mediaIds)] }
        return result
      },
      {},
    )
    return {
      version: 1,
      assets,
    }
  } catch {
    return EMPTY_MANIFEST
  }
}

function writeManifest(manifest: CacheManifest): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(manifest))
  } catch {
    throw new Error('Could not save the offline media index.')
  }
  if (typeof window !== 'undefined') window.dispatchEvent(new Event(CHANGE_EVENT))
}

export function offlineMediaAssetIds(media: Media): string[] {
  const content = media.content
  const ids = content.type === 'image' || content.type === 'audio'
    ? [content.blob_id]
    : content.type === 'video'
      ? [content.blob_id, content.thumbnail_blob_id ?? '']
      : content.type === 'slide_deck'
        ? content.pages.map((page) => page.blob_id ?? '')
        : []
  return [...new Set(ids.map((id) => id.trim()).filter(Boolean))]
}

export function isOfflineMediaItemCached(mediaId: string, assetIds: string[]): boolean {
  if (!assetIds.length) return false
  const manifest = readManifest()
  return assetIds.every((assetId) => manifest.assets[assetId]?.mediaIds.includes(mediaId))
}

export function getOfflineMediaItemIds(): string[] {
  if (!isTauri()) return []
  const manifest = readManifest()
  return [...new Set(Object.values(manifest.assets).flatMap((asset) => asset.mediaIds))]
}

export function getOfflineMediaAssetPath(assetId: string): string | null {
  if (!isTauri()) return null
  return readManifest().assets[assetId]?.path ?? null
}

export function nativeMediaAssetUrl(assetId: string): string | null {
  const path = getOfflineMediaAssetPath(assetId)
  if (!path) return null
  try {
    return convertFileSrc(path)
  } catch {
    return null
  }
}

export function isNativeMediaAssetUrl(url: string): boolean {
  return url.startsWith('asset://') || /^https?:\/\/asset\.localhost(?:\/|$)/.test(url)
}

export function subscribeOfflineMediaCache(onChange: () => void): () => void {
  if (typeof window === 'undefined') return () => {}
  window.addEventListener(CHANGE_EVENT, onChange)
  return () => window.removeEventListener(CHANGE_EVENT, onChange)
}

export async function cacheOfflineMediaItem(mediaId: string, assetIds: string[]): Promise<void> {
  if (!isTauri()) throw new Error('Offline media caching is available in the desktop app.')
  const uniqueAssetIds = [...new Set(assetIds.map((id) => id.trim()).filter(Boolean))]
  if (uniqueAssetIds.length === 0) throw new Error('This media item has no uploaded files to cache.')

  const priorManifest = readManifest()
  for (const assetId of uniqueAssetIds) {
    const path = await invoke<string | null>('offline_media_asset_path', { assetId })
      ?? await invoke<string>('cache_offline_media_asset', { mediaId, assetId })
    const manifest = readManifest()
    const current = manifest.assets[assetId]
    manifest.assets[assetId] = {
      path,
      mediaIds: [...new Set([...(current?.mediaIds ?? []), mediaId])],
    }
    writeManifest(manifest)
  }

  const staleAssetIds = Object.entries(priorManifest.assets)
    .filter(([assetId, entry]) => entry.mediaIds.includes(mediaId) && !uniqueAssetIds.includes(assetId))
    .map(([assetId]) => assetId)
  await removeOfflineMediaAssetsForItem(mediaId, staleAssetIds)
}

export async function removeOfflineMediaItem(mediaId: string): Promise<void> {
  const manifest = readManifest()
  const assetIds = Object.entries(manifest.assets)
    .filter(([, entry]) => entry.mediaIds.includes(mediaId))
    .map(([assetId]) => assetId)
  await removeOfflineMediaAssetsForItem(mediaId, assetIds)
}

async function removeOfflineMediaAssetsForItem(mediaId: string, assetIds: string[]): Promise<void> {
  for (const assetId of assetIds) {
    const manifest = readManifest()
    const current = manifest.assets[assetId]
    if (!current?.mediaIds.includes(mediaId)) continue
    const mediaIds = current.mediaIds.filter((id) => id !== mediaId)
    if (mediaIds.length > 0) {
      manifest.assets[assetId] = { ...current, mediaIds }
    } else {
      await invoke('remove_offline_media_asset', { assetId })
      delete manifest.assets[assetId]
    }
    writeManifest(manifest)
  }
}

export async function clearOfflineMediaCache(): Promise<void> {
  if (!isTauri()) return
  await invoke('clear_offline_media_cache')
  writeManifest(EMPTY_MANIFEST)
}

export async function openOfflineMediaFolder(): Promise<void> {
  if (!isTauri()) throw new Error('Opening the offline media folder is available in the desktop app.')
  await invoke('open_offline_media_folder')
}

export async function reconcileOfflineMediaCache(): Promise<void> {
  if (!isTauri()) return
  const manifest = readManifest()
  let changed = false
  for (const [assetId, entry] of Object.entries(manifest.assets)) {
    const path = await invoke<string | null>('offline_media_asset_path', { assetId })
    if (!path) {
      delete manifest.assets[assetId]
      changed = true
    } else if (entry.path !== path) {
      manifest.assets[assetId] = { ...entry, path }
      changed = true
    }
  }
  if (changed) writeManifest(manifest)
}
