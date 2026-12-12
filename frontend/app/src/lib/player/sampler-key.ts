import { MUSICAL_KEYS } from '@/lib/setlist-editor-constants'
import { resolveSongDataKey } from '@/lib/setlist-song-links'

/** Convert a song's stored key to the C-first key level used by the sampler. */
export function samplerKeyLevelFromSongData(
  data: Record<string, unknown> | null | undefined,
): number {
  const key = resolveSongDataKey(data)
  return samplerKeyLevelFromKey(key) ?? 0
}

/** Convert a displayed key symbol to the sampler's C-first key level. */
export function samplerKeyLevelFromKey(key: string | null | undefined): number | null {
  if (!key) return null
  const level = MUSICAL_KEYS.indexOf(key as (typeof MUSICAL_KEYS)[number])
  return level >= 0 ? level : null
}
