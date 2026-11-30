import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { AvTimerPanel } from '@/components/player/av/AvTimerPanel'
import { DEFAULT_AV_PREFERENCES } from '@/lib/player/av-preferences'

const { invoke, isTauri, useInfiniteQuery } = vi.hoisted(() => ({
  invoke: vi.fn(),
  isTauri: vi.fn(),
  useInfiniteQuery: vi.fn(),
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri }))
vi.mock('@tanstack/react-query', () => ({
  useInfiniteQuery,
  useQueryClient: () => ({}),
}))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))
vi.mock('@/components/player/av/AvBackgroundSelector', () => ({ AvBackgroundSelector: () => null }))

const audio = { mediaId: 'media-1', assetId: 'asset-1', title: 'Timer track' }
const audioMedia = {
  id: audio.mediaId,
  title: audio.title,
  content: { type: 'audio', blob_id: audio.assetId },
}

function panelProps(): ComponentProps<typeof AvTimerPanel> {
  const contentLayer = DEFAULT_AV_PREFERENCES.contentLayer
  return {
    title: 'Timer',
    audio,
    durationSeconds: 300,
    endsAtMs: null,
    now: 0,
    backgroundLayer: DEFAULT_AV_PREFERENCES.backgroundLayer,
    contentLayer,
    foregroundSettings: {
      contentLayer,
      bilingualEnabled: false,
      onContentLayerChange: vi.fn(),
      onBilingualChange: vi.fn(),
    },
    geometryOverlay: DEFAULT_AV_PREFERENCES.geometryOverlay,
    geometryOverlayOpacity: DEFAULT_AV_PREFERENCES.geometryOverlayOpacity,
    geometryOverlayColor: DEFAULT_AV_PREFERENCES.geometryOverlayColor,
    geometryOverlaySize: DEFAULT_AV_PREFERENCES.geometryOverlaySize,
    geometryOverlayThickness: DEFAULT_AV_PREFERENCES.geometryOverlayThickness,
    geometryOverlayRotatedBackground: DEFAULT_AV_PREFERENCES.geometryOverlayRotatedBackground,
    onAudioChange: vi.fn(),
    onDurationChange: vi.fn(),
    onStart: vi.fn(),
    onStop: vi.fn(),
    onDelete: vi.fn(),
    onSelectBackgroundPreset: vi.fn(),
    onSelectBackgroundAsset: vi.fn(),
    onSelectGeometryOverlay: vi.fn(),
    onSelectGeometryOverlayOpacity: vi.fn(),
    onSelectGeometryOverlayColor: vi.fn(),
    onSelectGeometryOverlaySize: vi.fn(),
    onSelectGeometryOverlayThickness: vi.fn(),
    onSelectGeometryOverlayRotatedBackground: vi.fn(),
  }
}

describe('AvTimerPanel', () => {
  beforeEach(() => {
    window.localStorage.clear()
    window.localStorage.setItem('avAudioOutputDevice', 'coreaudio:interface')
    window.localStorage.setItem('avAudioOutputChannelStart', '2')
    invoke.mockReset().mockResolvedValue(undefined)
    isTauri.mockReturnValue(true)
    useInfiniteQuery.mockReturnValue({
      data: { pages: [{ items: [audioMedia] }] },
      isLoading: false,
      isError: false,
      hasNextPage: false,
      isFetchingNextPage: false,
      fetchNextPage: vi.fn(),
    })
  })

  it('routes countdown audio through the selected native output and mutes the webview player', async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined)
    render(<AvTimerPanel {...panelProps()} />)

    await userEvent.setup().click(screen.getByRole('button', { name: 'player.av.timerStart' }))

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
    expect(play).not.toHaveBeenCalled()
  })
})
