import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { components } from '@/api/schema'
import { SongSampleControls } from '@/components/player/SongSampleControls'
import {
  SongTrackControlContext,
  type SongTrackControlContextValue,
} from '@/components/player/song-track-control-context'
import { prepareNativeSampler } from '@/lib/player/native-sampler'

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri: () => true }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const song = {
  id: 'song-1',
  data: { time: [6, 8], tempo: 90 },
} as components['schemas']['Song']
const stopped = { click: false, guide: false, pad: false, track: false }

describe('SongSampleControls in Tauri', () => {
  beforeEach(() => {
    invoke.mockReset().mockImplementation(async (command: string) => {
      if (command === 'audio_sample_state') return stopped
      if (command === 'audio_sample_toggle') return { ...stopped, click: true }
    })
  })

  it.each([false, true])('waits for the shared native preparation before enabling click (sectioned=%s)', async (sectioned) => {
    let finishPreparation!: () => void
    const pending = new Promise<void>((resolve) => { finishPreparation = resolve })
    let playback = stopped
    invoke.mockImplementation(async (command: string) => {
      if (command === 'audio_sample_prepare') return pending
      if (command === 'audio_sample_state') return playback
      if (command === 'audio_sample_toggle') {
        playback = { ...playback, click: !playback.click }
        return playback
      }
    })
    const startup = prepareNativeSampler()
    render(<SongSampleControls song={song} sectioned={sectioned} />)

    await waitFor(() => expect(invoke).toHaveBeenCalledWith(
      'audio_sample_set_song',
      { request: { songId: 'song-1', tempo: 90, time: [6, 8], keyLevel: 0, sections: [] } },
    ))
    expect(screen.getByRole('status')).toHaveTextContent('player.samples.preparing')
    expect(screen.getByRole('button', { name: 'player.samples.clickStart' })).toBeDisabled()

    finishPreparation()
    await startup
    await waitFor(() => expect(screen.getByRole('button', { name: 'player.samples.clickStart' })).toBeEnabled())
    fireEvent.click(screen.getByRole('button', { name: 'player.samples.clickStart' }))
    await screen.findByRole('button', { name: 'player.samples.clickStop' })
    expect(invoke).toHaveBeenCalledWith('audio_sample_toggle', { channel: 'click' })
    expect(invoke.mock.calls.filter(([command]) => command === 'audio_sample_prepare')).toHaveLength(1)
  })

  it('lets the user retry a failed preparation', async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === 'audio_sample_prepare') throw new Error('No audio output device')
      if (command === 'audio_sample_state') return stopped
    })
    render(<SongSampleControls song={song} />)
    expect(await screen.findByRole('alert')).toHaveTextContent('player.samples.prepareFailed No audio output device')
    expect(screen.getByRole('button', { name: 'player.samples.clickStart' })).toBeDisabled()

    invoke.mockResolvedValue(stopped)
    fireEvent.click(screen.getByRole('button', { name: 'player.samples.retry' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'player.samples.clickStart' })).toBeEnabled())
    expect(invoke.mock.calls.filter(([command]) => command === 'audio_sample_prepare')).toHaveLength(2)
  })

  it('allows playback on desktop versions without the preparation command', async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === 'audio_sample_prepare') throw 'Command audio_sample_prepare not allowed by ACL'
      if (command === 'audio_sample_state') return stopped
    })
    render(<SongSampleControls song={song} />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'player.samples.clickStart' })).toBeEnabled())
  })

  it('uses the guide-only section timeline without loading the backing track', async () => {
    Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
      configurable: true,
      value: vi.fn(),
    })
    const toggleTrack = vi.fn(async () => ({ ...stopped, track: true, guide: true }))
    const trackControls: SongTrackControlContextValue = {
      available: true,
      outlineReady: true,
      hasSections: true,
      sections: [{ name: 'Verse', bars: 2 }],
      ready: true,
      playing: false,
      error: false,
      audible: false,
      volume: 0.8,
      sectionCountInBeforeStart: true,
      togglePlayback: toggleTrack,
      changeVolume: vi.fn(),
    }
    render(
      <SongTrackControlContext.Provider value={trackControls}>
        <SongSampleControls song={song} sectioned />
      </SongTrackControlContext.Provider>,
    )

    const mode = screen.getByRole('combobox', { name: 'player.audio.mode' })
    fireEvent.click(mode)
    fireEvent.click(await screen.findByRole('option', { name: 'player.audio.modeOptions.guide' }))
    const startGuide = await screen.findByRole('button', { name: 'player.audio.guideStart' })
    await waitFor(() => expect(startGuide).toBeEnabled())
    fireEvent.click(startGuide)

    await waitFor(() => expect(invoke).toHaveBeenCalledWith(
      'audio_sample_toggle',
      { channel: 'guide_section' },
    ))
    expect(invoke).toHaveBeenCalledWith('audio_sample_set_song', {
      request: expect.objectContaining({ sections: trackControls.sections }),
    })
    expect(toggleTrack).not.toHaveBeenCalled()
  })

  it('lets a track without sections supply the count-in when starting with guide', async () => {
    const toggleTrack = vi.fn(async () => ({ ...stopped, track: true, guide: true }))
    const trackControls: SongTrackControlContextValue = {
      available: true,
      outlineReady: true,
      hasSections: false,
      sections: [],
      ready: true,
      playing: false,
      error: false,
      audible: false,
      volume: 0.8,
      sectionCountInBeforeStart: true,
      togglePlayback: toggleTrack,
      changeVolume: vi.fn(),
    }
    render(
      <SongTrackControlContext.Provider value={trackControls}>
        <SongSampleControls song={song} sectioned />
      </SongTrackControlContext.Provider>,
    )

    const startBoth = await screen.findByRole('button', { name: 'player.audio.bothStart' })
    await waitFor(() => expect(startBoth).toBeEnabled())
    fireEvent.click(startBoth)

    await waitFor(() => expect(toggleTrack).toHaveBeenCalledWith(true, true))
    expect(invoke).not.toHaveBeenCalledWith('audio_sample_toggle', { channel: 'guide_section' })
    expect(invoke).not.toHaveBeenCalledWith('audio_sample_toggle', { channel: 'guide' })
  })

  it('starts the dedicated section timeline from the guide sample button', async () => {
    const toggleTrack = vi.fn(async () => ({ ...stopped, track: true, guide: true }))
    const trackControls: SongTrackControlContextValue = {
      available: true,
      outlineReady: true,
      hasSections: true,
      sections: [{ name: 'Verse', bars: 2 }],
      ready: true,
      playing: false,
      error: false,
      audible: false,
      volume: 0.8,
      sectionCountInBeforeStart: true,
      togglePlayback: toggleTrack,
      changeVolume: vi.fn(),
    }
    render(
      <SongTrackControlContext.Provider value={trackControls}>
        <SongSampleControls song={song} />
      </SongTrackControlContext.Provider>,
    )

    const startGuide = await screen.findByRole('button', { name: 'player.samples.guideStart' })
    await waitFor(() => expect(startGuide).toBeEnabled())
    fireEvent.click(startGuide)

    await waitFor(() => expect(invoke).toHaveBeenCalledWith(
      'audio_sample_toggle',
      { channel: 'guide_section' },
    ))
    expect(invoke).toHaveBeenCalledWith('audio_sample_set_song', {
      request: expect.objectContaining({ sections: trackControls.sections }),
    })
    expect(toggleTrack).not.toHaveBeenCalled()
  })
})
