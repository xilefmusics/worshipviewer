import { getLocalStorage, safeGetItem, safeRemoveItem, safeSetItem } from '@/lib/browser-storage'

export const GUIDE_TRACK_LINK_STORAGE_KEY = 'wv_guide_track_linked'
export const GUIDE_TRACK_LINK_CHANGE_EVENT = 'wv-guide-track-link-change'

export function readGuideTrackLinkPreference(
  storage: Pick<Storage, 'getItem'> | null = getLocalStorage(),
): boolean {
  return safeGetItem(GUIDE_TRACK_LINK_STORAGE_KEY, storage) === 'true'
}

export function writeGuideTrackLinkPreference(
  linked: boolean,
  storage: Pick<Storage, 'setItem' | 'removeItem'> | null = getLocalStorage(),
): void {
  if (linked) {
    safeSetItem(GUIDE_TRACK_LINK_STORAGE_KEY, 'true', storage)
  } else {
    safeRemoveItem(GUIDE_TRACK_LINK_STORAGE_KEY, storage)
  }

  if (typeof globalThis.window !== 'undefined') {
    globalThis.window.dispatchEvent(new CustomEvent(GUIDE_TRACK_LINK_CHANGE_EVENT, { detail: linked }))
  }
}
