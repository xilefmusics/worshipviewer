import type { User } from '@/api/session'

export type AvatarPlan = { type: 'profile_picture'; userId: string } | { type: 'none' }

/** Resolve whether the dedicated profile-picture resource has an image to fetch. */
export function resolveAvatarPlan(
  user: Pick<User, 'id' | 'has_profile_picture'>,
): AvatarPlan {
  return user.has_profile_picture
    ? { type: 'profile_picture', userId: user.id }
    : { type: 'none' }
}

/** First two characters of the email (trimmed), uppercased; single char duplicated if length is 1. */
export function emailInitials(email: string): string {
  const s = email.trim()
  if (s.length === 0) return '?'
  if (s.length === 1) return s.toUpperCase()
  return s.slice(0, 2).toUpperCase()
}
