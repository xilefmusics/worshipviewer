import { createFileRoute, Outlet, useLocation, useNavigate, useRouterState } from '@tanstack/react-router'
import { useEffect, useState } from 'react'

import { CreateMediaDialog } from '@/components/media/CreateMediaDialog'
import { MediaListView } from '@/components/media/MediaListView'
import { emptyEditorReturnSearch } from '@/lib/player/player-editor-return'

export const Route = createFileRoute('/_hub/media')({
  component: MediaRoute,
})

function MediaRoute() {
  const location = useLocation()
  const navigate = useNavigate()
  const pathname = useRouterState({ select: (state) => state.location.pathname })
  const isEditor = /^\/media\/[^/]+$/.test(pathname)
  const search = location.search as Record<string, unknown>
  const backgroundOnly = search.is_background === 'true' || search.is_background === true
  const offlineOnly = search.offline_only === 'true' || search.offline_only === true
  const includeTracks = search.include_tracks === 'true' || search.include_tracks === true
  const [createOpen, setCreateOpen] = useState(false)

  useEffect(() => {
    if (isEditor) return
    const requested = search.new
    if (requested !== '1' && requested !== 1) return
    // eslint-disable-next-line react-hooks/set-state-in-effect -- latch the one-shot create query like the other hub routes
    setCreateOpen(true)
    void navigate({
      to: '/media',
      search: {
        is_background: backgroundOnly ? 'true' : undefined,
        offline_only: offlineOnly ? 'true' : undefined,
        include_tracks: includeTracks ? 'true' : undefined,
      },
      replace: true,
    })
  }, [backgroundOnly, includeTracks, isEditor, location.search, navigate, offlineOnly, search.new])

  if (isEditor) return <Outlet />
  return (
    <>
      <MediaListView backgroundOnly={backgroundOnly} offlineOnly={offlineOnly} includeTracks={includeTracks} />
      <CreateMediaDialog
        key={backgroundOnly ? 'backgrounds' : 'media'}
        open={createOpen}
        onOpenChange={setCreateOpen}
        defaultIsBackground={backgroundOnly}
        onCreated={(mediaId) => {
          setCreateOpen(false)
          void navigate({ to: '/media/$mediaId', params: { mediaId }, search: emptyEditorReturnSearch() })
        }}
      />
    </>
  )
}
