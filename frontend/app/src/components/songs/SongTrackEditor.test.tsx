import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import type { SongTrack } from '@/api/song-tracks'
import type { Song } from '@/api/songs-detail'
import { SongTrackEditor } from '@/components/songs/SongTrackEditor'
import { songDetailQueryKey } from '@/lib/setlist-detail-key'

const trackApi = vi.hoisted(() => ({
  uploadSongTrack: vi.fn(),
  patchSongTrack: vi.fn(),
  deleteSongTrack: vi.fn(),
}))

vi.mock('@/api/song-tracks', () => ({
  uploadSongTrack: (...args: unknown[]) => trackApi.uploadSongTrack(...args),
  patchSongTrack: (...args: unknown[]) => trackApi.patchSongTrack(...args),
  deleteSongTrack: (...args: unknown[]) => trackApi.deleteSongTrack(...args),
}))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const track: SongTrack = {
  id: 'track-1',
  format: 'mp3',
  offset_samples: 400,
  first_section_offset_beats: 0,
  sample_rate_hz: 44_100,
  byte_length: 417,
}

function renderEditor(trackValue: SongTrack | null = null) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  queryClient.setQueryData<Song>(songDetailQueryKey('song-1'), { id: 'song-1' } as Song)
  const rendered = render(
    <QueryClientProvider client={queryClient}>
      <SongTrackEditor songId="song-1" track={trackValue} disabled={false} />
    </QueryClientProvider>,
  )
  return { ...rendered, queryClient }
}

describe('SongTrackEditor', () => {
  it('uploads an MP3 with a negative first-beat sample offset', async () => {
    trackApi.uploadSongTrack.mockResolvedValue(track)
    const { queryClient } = renderEditor()
    const offset = screen.getByRole('spinbutton', { name: /songs\.editor\.trackOffsetLabel/ })
    fireEvent.change(offset, { target: { value: '-400' } })
    const file = new File(['audio'], 'track.mp3', { type: 'audio/mpeg' })
    fireEvent.change(screen.getByLabelText('songs.editor.trackChoose'), {
      target: { files: [file] },
    })

    await waitFor(() => expect(trackApi.uploadSongTrack).toHaveBeenCalledWith({
      songId: 'song-1',
      file,
      offsetSamples: -400,
      onProgress: expect.any(Function),
    }))
    await waitFor(() => expect(queryClient.getQueryData<Song>(songDetailQueryKey('song-1'))?.track).toEqual(track))
  })

  it('saves an offset change and removes the current track', async () => {
    trackApi.patchSongTrack.mockResolvedValue({ ...track, offset_samples: -800 })
    trackApi.deleteSongTrack.mockResolvedValue(undefined)
    renderEditor(track)
    const offset = screen.getByRole('spinbutton', { name: /songs\.editor\.trackOffsetLabel/ })
    fireEvent.change(offset, { target: { value: '-800' } })
    fireEvent.blur(offset)
    await waitFor(() => expect(trackApi.patchSongTrack).toHaveBeenCalledWith(expect.anything(), 'song-1', -800))

    fireEvent.click(screen.getByRole('button', { name: 'songs.editor.trackRemove' }))
    await waitFor(() => expect(trackApi.deleteSongTrack).toHaveBeenCalledWith(expect.anything(), 'song-1'))
  })
})
