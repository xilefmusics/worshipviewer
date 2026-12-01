import { fetchApiPathImage } from '@/api/blob-data'
import type { User } from '@/api/session'
import { resolveAvatarPlan } from '@/lib/user-avatar'

export type ProfileAvatarFields = Pick<User, 'id' | 'has_profile_picture'>

export type ResolvedProfileAvatar =
  | { kind: 'src'; src: string; revoke: (() => void) | null }
  | null

function objectUrlFromBlob(blob: Blob): ResolvedProfileAvatar {
  const src = URL.createObjectURL(blob)
  return { kind: 'src', src, revoke: () => URL.revokeObjectURL(src) }
}

/**
 * Profile avatars are served by the dedicated profile-picture resource.
 */
export async function resolveProfileAvatar(
  fields: ProfileAvatarFields,
  signal?: AbortSignal,
): Promise<ResolvedProfileAvatar> {
  const plan = resolveAvatarPlan(fields)
  if (plan.type === 'none') return null
  const blob = await fetchApiPathImage(
    `/api/v1/profile-pictures/${encodeURIComponent(plan.userId)}`,
    signal,
  )
  if (signal?.aborted) return null
  return blob ? objectUrlFromBlob(blob) : null
}
