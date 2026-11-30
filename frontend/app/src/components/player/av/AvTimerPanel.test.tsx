import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { AvTimerPanel } from '@/components/player/av/AvTimerPanel'
import { DEFAULT_AV_PREFERENCES } from '@/lib/player/av-preferences'

const { useInfiniteQuery } = vi.hoisted(() => ({
  useInfiniteQuery: vi.fn(),
}))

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
    playbackError: false,
    audioPlaying: false,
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
    onResumeAudio: vi.fn(),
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
    useInfiniteQuery.mockReturnValue({
      data: { pages: [{ items: [audioMedia] }] },
      isLoading: false,
      isError: false,
      hasNextPage: false,
      isFetchingNextPage: false,
      fetchNextPage: vi.fn(),
    })
  })

  it('starts the timer through its controller callback', async () => {
    const props = panelProps()
    render(<AvTimerPanel {...props} />)

    await userEvent.setup().click(screen.getByRole('button', { name: 'player.av.timerStart' }))

    expect(props.onStart).toHaveBeenCalledOnce()
  })
})
