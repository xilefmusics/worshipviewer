import { useQuery, useQueryClient } from '@tanstack/react-query'
import { createFileRoute, Link } from '@tanstack/react-router'
import { useTranslation } from 'react-i18next'

import { fetchMedia, mediaDetailKey } from '@/api/media'
import { songIdFromTrackMediaRouteId, songTrackAssetId } from '@/api/media-upload'
import { fetchSongForHubSlot, type Song } from '@/api/setlists-detail'
import type { components } from '@/api/schema'
import { PlayerAv } from '@/components/player/av/PlayerAv'
import { Button } from '@/components/ui/button'
import { songDetailQueryKey } from '@/lib/setlist-detail-key'

type Player = components['schemas']['Player']

export const Route = createFileRoute('/player/media/$mediaId')({
  component: DirectMediaPlayerPage,
})

export function playerFromReadyMedia(media: components['schemas']['Media']): Player | null {
  return {
    items: [{ type: 'media', id: media.id, title: media.title, content: media.content }],
    toc: [{ idx: 0, id: media.id, title: media.title, nr: '', liked: false }],
    scroll_type: 'one_page',
    scroll_type_cache_other_orientation: 'book',
    orientation: 'portrait',
    between_items: false,
    index: 0,
  }
}

export function playerFromReadySongTrack(song: Song, fallbackTitle: string): Player | null {
  if (!song.track) return null
  const title = song.data.titles?.[0]?.trim() || fallbackTitle
  const itemId = song.id
  return {
    items: [{
      type: 'media',
      id: itemId,
      title,
      content: {
        type: 'audio',
        blob_id: songTrackAssetId(song.track.id),
        duration_ms: 0,
      },
    }],
    toc: [{ idx: 0, id: itemId, title, nr: '', liked: false }],
    scroll_type: 'one_page',
    scroll_type_cache_other_orientation: 'book',
    orientation: 'portrait',
    between_items: false,
    index: 0,
  }
}

function DirectMediaPlayerPage() {
  const { t } = useTranslation()
  const { mediaId } = Route.useParams()
  const queryClient = useQueryClient()
  const songId = songIdFromTrackMediaRouteId(mediaId)
  const mediaQuery = useQuery({
    queryKey: mediaDetailKey(mediaId),
    enabled: songId == null,
    queryFn: ({ signal }) => fetchMedia(queryClient, mediaId, signal),
    retry: false,
  })
  const songQuery = useQuery({
    queryKey: songDetailQueryKey(songId ?? ''),
    enabled: songId != null,
    queryFn: ({ signal }) => fetchSongForHubSlot(queryClient, { id: songId ?? '', signal }),
    retry: false,
  })
  const player = songId == null
    ? mediaQuery.data ? playerFromReadyMedia(mediaQuery.data) : null
    : songQuery.data ? playerFromReadySongTrack(songQuery.data, t('player.untitled')) : null
  const isPending = songId == null ? mediaQuery.isPending : songQuery.isPending
  const isError = songId == null ? mediaQuery.isError : songQuery.isError
  const resourceTitle = songId == null
    ? mediaQuery.data?.title
    : songQuery.data?.data.titles?.[0]?.trim() || t('player.untitled')

  if (isPending) return <div className="flex min-h-dvh items-center justify-center p-6 text-[var(--color-muted-foreground)]">{t('common.load')}</div>
  if (isError || !player) {
    return <div className="mx-auto flex min-h-dvh max-w-lg flex-col items-center justify-center gap-4 p-6 text-center"><p role="alert" className="text-sm text-[var(--color-muted-foreground)]">{t('setlists.editor.directMediaUnavailable')}</p><Button asChild variant="outline"><Link to="/media">{t('media.editor.backToList')}</Link></Button></div>
  }
  const playerId = songId == null ? `direct-media:${mediaId}` : `direct-song-track:${songId}:${songQuery.data?.track?.id ?? ''}`
  return <PlayerAv type="setlist" id={playerId} player={player} allowNetworkFetch resourceTitle={resourceTitle} allowLibraryActions={false} backToOverride="/media" backAriaKeyOverride="media.editor.backToList" />
}
