import type { QueryClient } from '@tanstack/react-query'

import { api } from '@/api/client'
import { problemMessageFromBody } from '@/api/problem'
import type { components } from '@/api/schema'
import { redirectToLoginAfterUnauthorized } from '@/lib/api-unauthorized'
import { uploadSongTrack } from '@/api/media-upload'

export type SongTrack = components['schemas']['SongTrack']

async function requireTrack<T>(
  queryClient: QueryClient,
  result: { data?: T; error?: unknown; response: Response },
  fallback: string,
): Promise<T> {
  if (result.response.status === 401) {
    await redirectToLoginAfterUnauthorized(queryClient)
    throw new Error(fallback)
  }
  if (!result.response.ok || result.data == null) {
    throw new Error(problemMessageFromBody(result.error, fallback))
  }
  return result.data
}

export async function fetchSongTrack(
  queryClient: QueryClient,
  songId: string,
  signal?: AbortSignal,
): Promise<SongTrack> {
  const result = await api.GET('/api/v1/songs/{id}/track', {
    params: { path: { id: songId } },
    signal,
  })
  return requireTrack(queryClient, result, 'Could not load the song track.')
}

export async function patchSongTrack(
  queryClient: QueryClient,
  songId: string,
  offsetSamples: number,
  firstSectionOffsetBeats?: number,
): Promise<SongTrack> {
  const result = await api.PATCH('/api/v1/songs/{id}/track', {
    params: { path: { id: songId } },
    body: {
      offset_samples: offsetSamples,
      ...(firstSectionOffsetBeats == null
        ? {}
        : { first_section_offset_beats: firstSectionOffsetBeats }),
    },
  })
  return requireTrack(queryClient, result, 'Could not update the song track.')
}

export async function deleteSongTrack(queryClient: QueryClient, songId: string): Promise<void> {
  const result = await api.DELETE('/api/v1/songs/{id}/track', {
    params: { path: { id: songId } },
  })
  if (result.response.status === 401) {
    await redirectToLoginAfterUnauthorized(queryClient)
  }
  if (!result.response.ok) {
    throw new Error(problemMessageFromBody(result.error, 'Could not remove the song track.'))
  }
}

export { uploadSongTrack }
