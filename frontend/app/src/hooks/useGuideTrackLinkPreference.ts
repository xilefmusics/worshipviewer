import { useEffect, useState } from 'react'

import {
  GUIDE_TRACK_LINK_CHANGE_EVENT,
  readGuideTrackLinkPreference,
  writeGuideTrackLinkPreference,
} from '@/lib/guide-track-link-preference'

export function useGuideTrackLinkPreference(): [boolean, (linked: boolean) => void] {
  const [linked, setLinked] = useState(readGuideTrackLinkPreference)

  useEffect(() => {
    const refresh = (event?: Event) => {
      const detail = event instanceof CustomEvent ? event.detail : undefined
      setLinked(typeof detail === 'boolean' ? detail : readGuideTrackLinkPreference())
    }

    window.addEventListener(GUIDE_TRACK_LINK_CHANGE_EVENT, refresh)
    window.addEventListener('storage', refresh)
    return () => {
      window.removeEventListener(GUIDE_TRACK_LINK_CHANGE_EVENT, refresh)
      window.removeEventListener('storage', refresh)
    }
  }, [])

  function update(nextLinked: boolean): void {
    writeGuideTrackLinkPreference(nextLinked)
    setLinked(nextLinked)
  }

  return [linked, update]
}
