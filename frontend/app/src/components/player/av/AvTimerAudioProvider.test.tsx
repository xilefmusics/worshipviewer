import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { AvTimerAudioProvider } from '@/components/player/av/AvTimerAudioProvider'
import { useAvTimerAudio } from '@/components/player/av/av-timer-audio-context'

const { invoke, isTauri } = vi.hoisted(() => ({
  invoke: vi.fn(),
  isTauri: vi.fn(),
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri }))

const audio = { mediaId: 'media-1', assetId: 'asset-1', title: 'Timer track' }

function AudioControls() {
  const { playAudio, pauseAudio } = useAvTimerAudio()
  return (
    <>
      <button type="button" onClick={() => playAudio(audio, Date.now() + 60_000)}>
        Start audio
      </button>
      <button type="button" onClick={() => pauseAudio(true)}>
        Stop audio
      </button>
    </>
  )
}

describe('AvTimerAudioProvider', () => {
  beforeEach(() => {
    window.localStorage.clear()
    window.localStorage.setItem('avAudioOutputDevice', 'coreaudio:interface')
    window.localStorage.setItem('avAudioOutputChannelStart', '2')
    invoke.mockReset().mockResolvedValue(undefined)
    isTauri.mockReturnValue(true)
  })

  it('routes native timer audio and keeps the webview player muted', async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined)
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {})
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {})

    render(
      <AvTimerAudioProvider>
        <AudioControls />
      </AvTimerAudioProvider>,
    )

    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Start audio' }))

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('audio_play_timer_media', {
        request: {
          mediaId: audio.mediaId,
          assetId: audio.assetId,
          deviceId: 'coreaudio:interface',
          channelStart: 2,
          positionSeconds: 0,
          volume: 1,
          muted: false,
          playing: true,
          looped: true,
        },
      })
    })
    expect(document.querySelector('audio')).toHaveProperty('muted', true)
    expect(play).toHaveBeenCalledOnce()

    await user.click(screen.getByRole('button', { name: 'Stop audio' }))
    expect(invoke).toHaveBeenCalledWith('audio_stop_timer')
  })
})
