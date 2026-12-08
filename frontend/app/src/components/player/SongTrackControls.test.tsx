import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import type { SongTrack } from '@/api/song-tracks'
import { SongTrackControls } from '@/components/player/SongTrackControls'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: () => false,
}))
vi.mock('@/api/media-upload', () => ({ songTrackDataUrl: () => '/api/v1/songs/song-1/track/data' }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const track: SongTrack = {
  id: 'track-1',
  format: 'mp3',
  offset_samples: 0,
  sample_rate_hz: 44_100,
  byte_length: 417,
}

describe('SongTrackControls', () => {
  it('plays and seeks the attached song track', async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue()
    render(<SongTrackControls songId="song-1" track={track} />)

    const audio = document.querySelector('audio')!
    expect(audio).toHaveAttribute('src', '/api/v1/songs/song-1/track/data')
    await fireEvent.click(screen.getByRole('button', { name: 'player.track.play' }))
    await waitFor(() => expect(play).toHaveBeenCalledOnce())

    Object.defineProperty(audio, 'duration', { configurable: true, value: 120 })
    fireEvent.loadedMetadata(audio)
    fireEvent.change(screen.getByRole('slider', { name: 'player.track.position' }), {
      target: { value: '30' },
    })
    expect(audio.currentTime).toBe(30)
    play.mockRestore()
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
