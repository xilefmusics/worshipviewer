import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import type { components } from '@/api/schema'
import type { SongTrack } from '@/api/song-tracks'
import { SongTrackControls } from '@/components/player/SongTrackControls'

const browserSamplerMocks = vi.hoisted(() => ({
  stopBrowserSamplerTrack: vi.fn(),
  prepareBrowserSampler: vi.fn(async () => {}),
  prepareBrowserSongTrack: vi.fn(async () => {}),
  toggleBrowserSampler: vi.fn(async () => ({ click: false, guide: false, pad: false, track: true })),
}))

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: () => false,
}))
vi.mock('@/api/media-upload', () => ({ songTrackDataUrl: () => '/api/v1/songs/song-1/track/data' }))
vi.mock('@/lib/chord-engine', () => ({
  getChordEngine: async () => ({
    songOutline: () => [{ title: 'Verse', occurrence_index: 0, repeats: 1, beats: 8 }],
  }),
}))
vi.mock('@/lib/player/browser-sampler', () => ({
  configureBrowserSampler: vi.fn(),
  getBrowserSamplerPlayback: () => ({ click: false, guide: false, pad: false, track: false }),
  prepareBrowserSampler: browserSamplerMocks.prepareBrowserSampler,
  prepareBrowserSongTrack: browserSamplerMocks.prepareBrowserSongTrack,
  retainBrowserSampler: () => () => {},
  setBrowserSamplerMix: vi.fn(),
  stopBrowserSamplerTrack: browserSamplerMocks.stopBrowserSamplerTrack,
  toggleBrowserSampler: browserSamplerMocks.toggleBrowserSampler,
}))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const track: SongTrack = {
  id: 'track-1',
  format: 'mp3',
  offset_samples: 0,
  first_section_offset_beats: 0,
  sample_rate_hz: 44_100,
  byte_length: 417,
}

describe('SongTrackControls', () => {
  it('loads the track with chord-derived section lengths', async () => {
    const song = {
      data: { time: [4, 4], tempo: 120, key: { level: 0 }, sections: [] },
    } as unknown as components['schemas']['Song']
    render(<SongTrackControls songId="song-1" track={track} song={song} />)

    await waitFor(() => expect(browserSamplerMocks.prepareBrowserSongTrack).toHaveBeenCalledWith(
      expect.objectContaining({ sections: [{ name: 'Verse', bars: 2 }] }),
    ))
    await fireEvent.click(screen.getByRole('button', { name: 'player.track.play' }))
    await waitFor(() => expect(browserSamplerMocks.toggleBrowserSampler).toHaveBeenCalledWith(
      'track',
      expect.objectContaining({ sections: [{ name: 'Verse', bars: 2 }] }),
    ))
  })

  it('stops on song change and leaves the next downloaded track idle', async () => {
    vi.clearAllMocks()
    const { rerender } = render(<SongTrackControls songId="song-1" track={track} />)
    const play = screen.getByRole('button', { name: 'player.track.play' })
    await waitFor(() => expect(play).toBeEnabled())
    fireEvent.click(play)
    await screen.findByRole('button', { name: 'player.track.pause' })
    rerender(<SongTrackControls songId="song-2" track={{ ...track, id: 'track-2' }} />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'player.track.play' })).toBeEnabled())
    expect(browserSamplerMocks.stopBrowserSamplerTrack).toHaveBeenCalledTimes(1)
    expect(browserSamplerMocks.toggleBrowserSampler).toHaveBeenCalledTimes(1)
  })

  it('hides controls when no track is available or the player is offline', () => {
    const { rerender } = render(<SongTrackControls songId="song-1" track={null} />)
    expect(screen.queryByTestId('song-track-controls')).toBeNull()
    rerender(<SongTrackControls songId="song-1" track={track} online={false} />)
    expect(screen.queryByTestId('song-track-controls')).toBeNull()
  })

  it('renders a compact playback menu into the player header slot', () => {
    const headerSlot = document.createElement('div')
    document.body.append(headerSlot)
    const { unmount } = render(
      <SongTrackControls songId="song-1" track={track} compact portalTarget={headerSlot} />,
    )

    expect(headerSlot).toContainElement(screen.getByRole('button', { name: 'player.track.title' }))
    fireEvent.click(screen.getByRole('button', { name: 'player.track.title' }))
    expect(screen.getByRole('button', { name: 'player.track.play' })).toBeVisible()

    unmount()
    headerSlot.remove()
  })
})
