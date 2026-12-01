import { useEffect, useState } from 'react'

import { resolveProfileAvatar } from '@/api/resolve-profile-avatar'
import type { User } from '@/api/session'
import { emailInitials } from '@/lib/user-avatar'

/**
 * Profile image: fetches the dedicated profile-picture endpoint when available; falls back to two-letter initials from email.
 */
export function useUserAvatarDisplay(user: User) {
  const [resolved, setResolved] = useState<{
    src: string
    revoke: (() => void) | null
  } | null>(null)
  const [failedSrc, setFailedSrc] = useState<string | null>(null)

  /* eslint-disable react-hooks/set-state-in-effect */
  useEffect(() => {
    const ac = new AbortController()

    setResolved((prev) => {
      if (prev?.revoke) prev.revoke()
      return null
    })
    setFailedSrc(null)

    const fields = {
      id: user.id,
      has_profile_picture: user.has_profile_picture,
    }

    void (async () => {
      try {
        const r = await resolveProfileAvatar(fields, ac.signal)
        if (ac.signal.aborted) {
          if (r?.revoke) r.revoke()
          return
        }
        if (!r) {
          setResolved(null)
          return
        }
        setResolved({ src: r.src, revoke: r.revoke })
      } catch {
        // network / abort
      }
    })()

    return () => {
      ac.abort()
      setResolved((prev) => {
        if (prev?.revoke) prev.revoke()
        return null
      })
    }
  }, [user.id, user.has_profile_picture])
  /* eslint-enable react-hooks/set-state-in-effect */

  const imageSrc = resolved && failedSrc !== resolved.src ? resolved.src : null

  return {
    imageSrc,
    onImageError: () => {
      if (resolved?.src) setFailedSrc(resolved.src)
    },
    initials: emailInitials(user.email),
  }
}
