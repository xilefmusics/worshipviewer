import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { components } from '@/api/schema'
import { PlayerAv } from '@/components/player/av/PlayerAv'
import { buildAvProjectionCommand } from '@/lib/player/av-projection-protocol'

const navigate = vi.fn()
const broadcast = vi.fn()
const closeSync = vi.fn()
const writeSessionState = vi.fn()
const writeProjectionSnapshot = vi.fn()
const writePreferences = vi.fn()
const setIndexSearchSync = vi.fn()
const readSessionState = vi.fn()
const readPreferences = vi.fn()
const readViewState = vi.fn()
const writeViewState = vi.fn()

let viewState = { transposeByItem: {}, languageByItem: { 0: 1 } }
let projectionListener: ((message: unknown) => void) | null = null
let projectionSnapshot: unknown = null
let activeSession = false

vi.mock('@tanstack/react-router', () => ({
  Link: ({ children, ...props }: { children?: ReactNode } & Record<string, unknown>) => (
    <a {...props}>{children}</a>
  ),
  useNavigate: () => navigate,
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
  }),
}))

vi.mock('@/hooks/useMediaQuery', () => ({
  useMediaQuery: () => false,
}))

vi.mock('@/hooks/usePlayerIndexSearchSync', () => ({
  usePlayerIndexSearchSync: (...args: unknown[]) => setIndexSearchSync(...args),
}))

let bilingualEnabled = false

vi.mock('@/hooks/useTocMultilingualPreference', () => ({
  useTocMultilingualPreference: () => true,
}))

vi.mock('@/hooks/useAvBilingualPreference', () => ({
  useAvBilingualPreference: () => bilingualEnabled,
}))

vi.mock('@/lib/player/av-projection-sync', () => ({
  AV_PROJECTION_SHARED_SESSION_ID: 'shared',
  createAvProjectionChannel: (_sessionId: string, listener?: (message: unknown) => void) => {
    projectionListener = listener ?? null
    return {
      send: broadcast,
      close: closeSync,
      readLatestCommand: vi.fn(),
    }
  },
  createAvProjectionSync: () => ({
    broadcast,
    close: closeSync,
    readLatest: vi.fn(),
  }),
  getAvProjectionSessionId: () => 'shared',
  hasRecentAvOutput: () => false,
  newAvOutputWindowName: () => 'wv-av-output-test',
  readAvProjectionSnapshot: () => projectionSnapshot,
  writeAvProjectionSnapshot: (...args: unknown[]) => {
    writeProjectionSnapshot(...args)
    projectionSnapshot = args[1]
  },
}))

vi.mock('@/lib/player/av-preferences', () => ({
  AV_TEXT_SHADOW_LIGHT_THRESHOLD: 50,
  DEFAULT_AV_PREFERENCES: {
    contentLayer: {
      maxLinesPerSlide: 2,
      balanceSlideLines: true,
      fontSize: 60,
      fontFamily: 'rubik',
      textAlign: 'center',
      verticalAlign: 'center',
      horizontalAlign: 'center',
      textShadow: 'none',
      textTransform: 'uppercase',
      primaryTextLightness: 100,
      secondaryTextLightness: 65,
    },
    backgroundLayer: { preset: 2 },
    geometryOverlay: 'none',
    geometryOverlayRotatedBackground: false,
    geometryOverlayOpacity: 77,
    geometryOverlayColor: 77,
    geometryOverlaySize: 77,
    geometryOverlayThickness: 77,
    transition: { style: 'none', durationMs: 0 },
    projection: { outputFullscreenOnDblClick: true },
  },
  resolveAvTextLightness: (value: unknown, fallback: number) =>
    typeof value === 'number' && Number.isFinite(value)
      ? Math.min(100, Math.max(0, Math.trunc(value)))
      : fallback,
  normalizeAvBackgroundPreset: () => 2,
  normalizeAvGeometryOverlay: (value: unknown) =>
    ['none', 'cross', 'inverted_cross', 'sliced_square', 'sliced_rectangle', 'circle', 'square', 'rectangle', 'triangle', 'inverted_triangle', 'diamond', 'heart'].includes(value as string)
      ? value
      : 'none',
  buildAvProjectionPayload: (input: unknown) => input,
  effectiveAvTransition: (transition: unknown) => transition,
  readAvPreferences: () => readPreferences(),
  writeAvPreferences: (...args: unknown[]) => writePreferences(...args),
}))

vi.mock('@/lib/player/av-session-state', () => ({
  isActiveAvSession: () => activeSession,
  markActiveAvSession: () => { activeSession = true },
  readAvSessionState: (...args: unknown[]) => readSessionState(...args),
  writeAvSessionState: (...args: unknown[]) => writeSessionState(...args),
}))

vi.mock('@/lib/player/player-view-state', () => ({
  readPlayerViewState: (...args: unknown[]) => readViewState(...args),
  writePlayerViewState: (...args: unknown[]) => writeViewState(...args),
  setLanguageForItem: (state: unknown, itemIndex: number, languageIndex: number) => {
    const next = state as { languageByItem?: Record<number, number> }
    return {
      ...(next ?? {}),
      languageByItem: { ...(next?.languageByItem ?? {}), [itemIndex]: languageIndex },
    }
  },
  clearLanguageForItem: (state: unknown, itemIndex: number) => {
    const next = state as { languageByItem?: Record<number, number> }
    const languageByItem = { ...(next?.languageByItem ?? {}) }
    delete languageByItem[itemIndex]
    return { ...(next ?? {}), languageByItem }
  },
}))

vi.mock('@/components/player/PlayerEditMenu', () => ({
  PlayerEditMenu: () => null,
}))

vi.mock('@/components/player/av/AvOutlinePanel', () => ({
  AvOutlinePanel: ({ rows }: { rows: Array<{ label: string; slideIndex: number }> }) => (
    <div data-testid="outline-rows">{rows.map((row) => row.label).join('|')}</div>
  ),
}))

vi.mock('@/components/player/av/AvSectionShortcuts', () => ({
  AvSectionShortcuts: () => null,
}))

vi.mock('@/components/player/av/AvTimerPanel', () => ({
  AvTimerPanel: ({ onDelete }: { onDelete: () => void }) => (
    <section data-testid="timer-panel">
      <button type="button" onClick={onDelete}>player.av.timerDelete</button>
    </section>
  ),
}))

vi.mock('@/components/player/av/AvBackgroundSelector', () => ({
  AvBackgroundSelector: () => <div data-testid="background-selector" />,
}))

vi.mock('@/components/player/av/AvSlideView', () => ({
  AvSlideView: ({
    contentText,
    contentLines,
    deckPage,
    timedPreview,
    contentLayer,
    geometryOverlay,
    geometryOverlayOpacity,
    screenState,
  }: {
    contentText?: string
    contentLines?: Array<{ primary: string; secondary?: string }>
    deckPage?: { mediaId: string; assetId: string }
    timedPreview?: { kind: string; title: string }
    contentLayer?: { fontSize: number }
    geometryOverlay?: string
    geometryOverlayOpacity?: number
    screenState?: string
  }) => (
    <div
      data-testid="preview-text"
      data-font-size={contentLayer?.fontSize}
      data-geometry-overlay={geometryOverlay}
      data-geometry-overlay-opacity={geometryOverlayOpacity}
    >
      {screenState === 'blank' || screenState === 'blackout'
        ? ''
        : timedPreview
        ? `media:${timedPreview.kind}:${timedPreview.title}`
        : deckPage
          ? `deck:${deckPage.mediaId}:${deckPage.assetId}`
          : contentLines
            ? contentLines
                .map((line) =>
                  line.secondary ? `${line.primary}|${line.secondary}` : line.primary,
                )
                .join('//')
            : contentText}
    </div>
  ),
}))

vi.mock('@/components/player/av/AvSlidesPanel', () => ({
  AvSlidesPanel: ({
    entries,
    currentSlideIndex,
    onSelectSlide,
    onSelectBackgroundPreset,
    foregroundSettings,
  }: {
    entries: Array<{ text: string; slideIndex: number }>
    currentSlideIndex: number | null
    onSelectSlide: (slideIndex: number) => void
    onSelectBackgroundPreset?: (preset: number) => void
    foregroundSettings?: {
      contentLayer: { fontSize: number; maxLinesPerSlide: number }
      onContentLayerChange: (partial: { fontSize?: number; maxLinesPerSlide?: number }) => void
    }
  }) => (
    <div>
      <div data-testid="slide-entry-texts">{entries.map((entry) => entry.text).join('|')}</div>
      <div data-testid="selected-slide-index">{String(currentSlideIndex)}</div>
      {onSelectBackgroundPreset ? (
        <button type="button" onClick={() => onSelectBackgroundPreset(4)}>
          Set shared background 4
        </button>
      ) : null}
      {foregroundSettings ? (
        <>
          <div data-testid="foreground-font-size">{foregroundSettings.contentLayer.fontSize}</div>
          <div data-testid="foreground-lines-per-slide">
            {foregroundSettings.contentLayer.maxLinesPerSlide}
          </div>
          <button
            type="button"
            onClick={() => foregroundSettings.onContentLayerChange({ fontSize: 72 })}
          >
            Set foreground font size 72
          </button>
          <button
            type="button"
            onClick={() => foregroundSettings.onContentLayerChange({ maxLinesPerSlide: 3 })}
          >
            Set foreground lines per slide 3
          </button>
        </>
      ) : null}
      {entries.map((entry) => (
        <button
          key={entry.slideIndex}
          type="button"
          onClick={() => onSelectSlide(entry.slideIndex)}
        >
          Select slide {entry.slideIndex}
        </button>
      ))}
    </div>
  ),
}))

vi.mock('@/components/player/PlayerTocSidebar', () => ({
  PlayerTocSidebar: ({
    currentLanguageIndex,
    onSelect,
    topRows,
  }: {
    currentLanguageIndex: number | null
    onSelect: (sourceIdx: number, languageIndex: number | null) => void
    topRows?: ReactNode
  }) => (
    <div>
      {topRows}
      <div data-testid="toc-current-language">{String(currentLanguageIndex)}</div>
      <button type="button" onClick={() => onSelect(0, 1)}>
        German row
      </button>
      <button type="button" onClick={() => onSelect(0, 0)}>
        English row
      </button>
    </div>
  ),
}))

type Player = components['schemas']['Player']

const player = {
  index: 0,
  toc: [
    {
      idx: 0,
      nr: '1',
      title: 'Anchor',
      id: 'song-1',
      liked: false,
    },
  ],
  items: [
    {
      type: 'chords',
      language: 'de',
      song: {
        id: 'song-1',
        blobs: [],
        not_a_song: false,
        owner: 'user:test',
        user_specific_addons: { liked: false },
        data: {
          sections: [
            {
              title: 'Verse 1',
              lines: [
                {
                  parts: [{ comment: false, languages: ['Hello', 'Hallo'] }],
                },
              ],
            },
            {
              title: 'Chorus',
              lines: [
                {
                  parts: [{ comment: false, languages: ['Goodbye', 'Tschuess'] }],
                },
              ],
            },
          ],
          languages: ['en', 'de'],
          titles: ['Anchor', 'Anker'],
        },
      },
    },
  ] as Player['items'],
} as Player

const secondSongItem = {
  type: 'chords',
  language: 'en',
  song: {
    id: 'song-2',
    blobs: [],
    not_a_song: false,
    owner: 'user:test',
    user_specific_addons: { liked: false },
    data: {
      sections: [
        {
          title: 'Verse 1',
          lines: [
            {
              parts: [{ comment: false, languages: ['Second song line'] }],
            },
          ],
        },
      ],
      languages: ['en'],
      titles: ['Second Song'],
    },
  },
} as Player['items'][number]

const twoItemPlayer = {
  index: 0,
  toc: [
    {
      idx: 0,
      nr: '1',
      title: 'Anchor',
      id: 'song-1',
      liked: false,
    },
    {
      idx: 1,
      nr: '2',
      title: 'Second Song',
      id: 'song-2',
      liked: false,
    },
  ],
  items: [...player.items, secondSongItem],
} as Player

beforeEach(() => {
  window.localStorage.setItem('avOutputAutoOpen', 'false')
  bilingualEnabled = false
  projectionListener = null
  projectionSnapshot = null
  activeSession = false
  navigate.mockReset()
  broadcast.mockReset()
  closeSync.mockReset()
  writeSessionState.mockReset()
  writeProjectionSnapshot.mockReset()
  writePreferences.mockReset()
  setIndexSearchSync.mockReset()
  readSessionState.mockReset().mockReturnValue({
    itemIndex: 0,
    slideIndex: 0,
    screenState: 'live',
  })
  readPreferences.mockReset().mockReturnValue({
    contentLayer: {
      maxLinesPerSlide: 2,
      balanceSlideLines: true,
      fontSize: 60,
      fontFamily: 'rubik',
      textAlign: 'center',
      verticalAlign: 'center',
      horizontalAlign: 'center',
      textShadow: 'none',
      textTransform: 'uppercase',
      primaryTextLightness: 100,
      secondaryTextLightness: 65,
    },
    backgroundLayer: { preset: 2 },
    geometryOverlay: 'none',
    geometryOverlayRotatedBackground: false,
    geometryOverlayOpacity: 77,
    geometryOverlayColor: 77,
    geometryOverlaySize: 77,
    geometryOverlayThickness: 77,
    transition: { style: 'none', durationMs: 0 },
    projection: { outputFullscreenOnDblClick: true },
  })
  viewState = { transposeByItem: {}, languageByItem: { 0: 1 } }
  readViewState.mockReset().mockReturnValue(viewState)
  writeViewState.mockReset().mockImplementation((...args: unknown[]) => {
    const next = args[2] as typeof viewState
    viewState = next
  })
})

describe('PlayerAv', () => {
  it('clears the saved projection before opening a new output', async () => {
    projectionSnapshot = buildAvProjectionCommand({
      sessionId: 'shared',
      commandId: 41,
      content: { type: 'video', mediaId: 'old-media', assetId: 'old-asset' },
      contentLayer: readPreferences().contentLayer,
      backgroundLayer: { preset: 2 },
      transition: readPreferences().transition,
      screenState: 'live',
      itemTitle: 'Previous video',
      nextPreview: null,
      playback: { action: 'play', volume: 1, muted: false, loop: false, issuedAtMs: 1 },
    })

    render(<PlayerAv type="setlist" id="setlist-1" player={player} allowNetworkFetch={false} />)

    await waitFor(() => expect(writeProjectionSnapshot).toHaveBeenCalledOnce())
    const [sessionId, command] = writeProjectionSnapshot.mock.lastCall as [
      string,
      { commandId: number; intent: string; content: { type: string }; screenState: string; playback?: unknown },
    ]
    expect(sessionId).toBe('shared')
    expect(command).toMatchObject({
      commandId: 42,
      intent: 'clear',
      content: { type: 'empty' },
      screenState: 'blank',
    })
    expect(command.playback).toBeUndefined()
    expect(screen.getByTestId('preview-text')).toBeEmptyDOMElement()
  })

  it('restores the existing projection and running timer for the same AV session', async () => {
    const endsAtMs = Date.now() + 60_000
    const timer = {
      id: 'timer-1',
      audio: { mediaId: 'audio-1', assetId: 'asset-1', title: 'Countdown audio' },
      durationSeconds: 60,
      endsAtMs,
    }
    activeSession = true
    readSessionState.mockReturnValue({
      itemIndex: 0,
      slideIndex: 0,
      screenState: 'live',
      projected: { itemIndex: 0, slideIndex: 0, screenState: 'live' },
      timerItems: [timer],
      selectedTimerId: timer.id,
      livePlayback: null,
      controllerVolume: 1,
      controllerMuted: false,
      controllerLoop: false,
    })
    projectionSnapshot = buildAvProjectionCommand({
      sessionId: 'shared',
      commandId: 7,
      content: { type: 'timer', endsAtMs },
      contentLayer: readPreferences().contentLayer,
      backgroundLayer: { preset: 2 },
      transition: readPreferences().transition,
      screenState: 'live',
      itemTitle: 'Timer',
      nextPreview: null,
    })

    render(<PlayerAv type="setlist" id="setlist-1" player={player} allowNetworkFetch={false} />)

    await waitFor(() => expect(writeSessionState).toHaveBeenCalledWith(
      'setlist',
      'setlist-1',
      expect.objectContaining({
        projected: { itemIndex: 0, slideIndex: 0, screenState: 'live' },
        timerItems: [timer],
        selectedTimerId: 'timer-1',
      }),
    ))
    expect(writeProjectionSnapshot).not.toHaveBeenCalled()
    expect(broadcast).not.toHaveBeenCalledWith(expect.objectContaining({ intent: 'clear' }))
  })

  it('keeps the automatically opened output when leaving the player', async () => {
    window.localStorage.removeItem('avOutputAutoOpen')
    const output = { close: vi.fn(), opener: window }
    const open = vi.spyOn(window, 'open').mockReturnValue(output as unknown as Window)
    const { unmount } = render(<PlayerAv type="setlist" id="setlist-1" player={player} allowNetworkFetch={false} />)
    await waitFor(() => expect(open).toHaveBeenCalledTimes(1), { timeout: 2500 })
    expect(output.opener).toBeNull()
    expect(screen.queryByRole('button', { name: /player\.av\.openOutput/ })).not.toBeInTheDocument()
    unmount()
    expect(output.close).not.toHaveBeenCalled()
    open.mockRestore()
    window.localStorage.removeItem('avOutputAutoOpen')
  })

  it('keeps the automatically opened output when the controller page is hidden', async () => {
    window.localStorage.setItem('avOutputAutoOpen', 'true')
    const output = { close: vi.fn(), opener: window }
    const open = vi.spyOn(window, 'open').mockReturnValue(output as unknown as Window)
    const { unmount } = render(<PlayerAv type="setlist" id="setlist-1" player={player} allowNetworkFetch={false} />)
    await waitFor(() => expect(open).toHaveBeenCalledTimes(1), { timeout: 2500 })
    window.dispatchEvent(new Event('pagehide'))
    expect(output.close).not.toHaveBeenCalled()
    unmount()
    expect(output.close).not.toHaveBeenCalled()
    open.mockRestore()
    window.localStorage.removeItem('avOutputAutoOpen')
  })

  it('allows one timer and deletes it from the player', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    const addTimerButton = screen.getByRole('button', { name: 'player.av.addTimer' })
    await user.click(addTimerButton)
    await user.click(addTimerButton)

    expect(screen.getAllByRole('option', { name: 'player.av.timerTitle' })).toHaveLength(1)
    expect(screen.getByTestId('timer-panel')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'player.av.timerDelete' }))

    expect(screen.queryByRole('option', { name: 'player.av.timerTitle' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('timer-panel')).not.toBeInTheDocument()
  })

  it('retries a shared background change after the room reconnects', async () => {
    const user = userEvent.setup()
    const onSharedBackgroundChange = vi.fn()
      .mockReturnValueOnce(false)
      .mockReturnValue(true)
    const props = {
      type: 'setlist' as const,
      id: 'setlist-1',
      player,
      allowNetworkFetch: false,
      sharedBackgroundLayer: null,
      onSharedBackgroundChange,
      roomConnectionStatus: 'reconnecting',
    }
    const { rerender } = render(<PlayerAv {...props} />)

    await user.click(screen.getByRole('button', { name: 'Set shared background 4' }))

    expect(onSharedBackgroundChange).toHaveBeenCalledExactlyOnceWith({ preset: 4 })

    rerender(<PlayerAv {...props} roomConnectionStatus="connected" />)

    await waitFor(() => {
      expect(onSharedBackgroundChange).toHaveBeenCalledTimes(2)
    })
    expect(onSharedBackgroundChange).toHaveBeenLastCalledWith({ preset: 4 })
  })

  it('applies foreground changes to saved AV preferences and projected output', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Set foreground font size 72' }))

    expect(screen.getByTestId('foreground-font-size')).toHaveTextContent('72')
    expect(writePreferences).toHaveBeenLastCalledWith(expect.objectContaining({
      contentLayer: expect.objectContaining({ fontSize: 72 }),
    }))
    await waitFor(() => {
      expect(broadcast.mock.calls.some(([command]) => (
        (command as { contentLayer?: { fontSize?: number } }).contentLayer?.fontSize === 72
      ))).toBe(true)
    })

    await user.click(screen.getByRole('button', { name: 'Set foreground lines per slide 3' }))

    expect(screen.getByTestId('foreground-lines-per-slide')).toHaveTextContent('3')
    expect(writePreferences).toHaveBeenLastCalledWith(expect.objectContaining({
      contentLayer: expect.objectContaining({ maxLinesPerSlide: 3 }),
    }))
    await waitFor(() => {
      expect(broadcast.mock.calls.some(([command]) => (
        (command as { contentLayer?: { maxLinesPerSlide?: number } }).contentLayer?.maxLinesPerSlide === 3
      ))).toBe(true)
    })
  })

  it('renders a supplied TOC sidebar in the player body', () => {
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
        tocSidebar={<div data-testid="custom-toc-sidebar">Queue</div>}
      />,
    )

    expect(screen.getByTestId('custom-toc-sidebar')).toBeInTheDocument()
    expect(screen.queryByTestId('toc-current-language')).not.toBeInTheDocument()
  })

  it('keeps AV item keyboard navigation with a supplied TOC', async () => {
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={twoItemPlayer}
        allowNetworkFetch={false}
        tocSidebar={<button type="button">Queue</button>}
      />,
    )

    expect(screen.getByRole('button', { name: 'Queue' })).toBeInTheDocument()

    await user.keyboard('n')

    expect(screen.getByText('Second Song')).toBeInTheDocument()
  })

  it('jumps directly to numbered chorus occurrences with modifier shortcuts', async () => {
    const user = userEvent.setup()
    viewState = { transposeByItem: {}, languageByItem: { 0: 0 } }
    readViewState.mockReturnValue(viewState)

    const sourceItem = player.items[0] as Extract<Player['items'][number], { type: 'chords' }>
    const repeatedItem = {
      ...sourceItem,
      language: 'en',
      song: {
        ...sourceItem.song,
        data: {
          ...sourceItem.song.data,
          languages: ['en'],
          sections: [
            {
              title: 'Verse 1',
              repeat_count: 1,
              lines: [{ parts: [{ comment: false, languages: ['Verse line'] }] }],
            },
            {
              title: 'Chorus 1',
              repeat_count: 1,
              lines: [{ parts: [{ comment: false, languages: ['First chorus'] }] }],
            },
            {
              title: 'Chorus 2',
              repeat_count: 1,
              lines: [{ parts: [{ comment: false, languages: ['Second chorus'] }] }],
            },
          ],
        },
      },
    } as Player['items'][number]
    const repeatedChorusPlayer = { ...player, items: [repeatedItem] } as Player

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={repeatedChorusPlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.keyboard('c')
    expect(screen.getByTestId('preview-text')).toHaveTextContent('First chorus')

    await user.keyboard('{Shift>}c{/Shift}')
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Second chorus')
  })

  it('shows the header language switcher and updates AV content from it', async () => {
    viewState = { transposeByItem: {}, languageByItem: { 0: 0 } }
    readViewState.mockReturnValue(viewState)
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))
    expect(screen.getByRole('button', { name: 'player.language.current' })).toHaveTextContent('en')
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Hello')

    await user.click(screen.getByRole('button', { name: 'player.language.current' }))
    await user.click(screen.getByRole('button', { name: 'de' }))

    expect(screen.getByRole('button', { name: 'player.language.current' })).toHaveTextContent('de')
    expect(screen.getByText('Anker')).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Hallo')

    await waitFor(() => {
      expect(writeViewState).toHaveBeenCalledWith(
        'setlist',
        'setlist-1',
        expect.objectContaining({
          languageByItem: { 0: 1 },
        }),
      )
    })
  })

  it('reads the stored per-item language and updates AV content from the TOC selection', async () => {
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))
    expect(screen.getByTestId('toc-current-language')).toHaveTextContent('1')
    expect(screen.getByText('Anker')).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Hallo')
    expect(screen.getByTestId('slide-entry-texts')).toHaveTextContent('Hallo|Tschuess')

    await user.click(screen.getByRole('button', { name: 'English row' }))

    expect(screen.getByTestId('toc-current-language')).toHaveTextContent('0')
    expect(screen.getByText('Anchor')).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Hello')
    expect(screen.getByTestId('slide-entry-texts')).toHaveTextContent('Hello|Goodbye')

    await waitFor(() => {
      expect(writeViewState).toHaveBeenCalledWith(
        'setlist',
        'setlist-1',
        expect.objectContaining({
          languageByItem: { 0: 0 },
        }),
      )
    })
  })

  it('shows bilingual structured preview content when the preference is enabled', async () => {
    bilingualEnabled = true
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Hallo|Hello')
  })

  it('applies a song foreground and background snapshot over player defaults', async () => {
    const slotOverridePlayer = {
      ...player,
      toc: [
        {
          ...player.toc[0]!,
          background: {
            preset: 2,
            geometry_overlay: 'circle',
            geometry_overlay_rotated_background: true,
            geometry_overlay_opacity: 42,
            geometry_overlay_color: 66,
            geometry_overlay_size: 71,
            geometry_overlay_thickness: 83,
          },
          foreground: {
            bilingual_enabled: true,
            content_layer: {
              max_lines_per_slide: 3,
              balance_slide_lines: false,
              font_size: 72,
              font_family: 'arial',
              text_align: 'left',
              vertical_align: 'bottom',
              horizontal_align: 'right',
              text_shadow: 'medium',
              text_transform: 'capitalize',
              primary_text_lightness: 92,
              secondary_text_lightness: 58,
            },
          },
        },
      ],
    } as Player
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={slotOverridePlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Hallo|Hello')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-font-size', '72')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-geometry-overlay', 'circle')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-geometry-overlay-opacity', '42')
    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const payload = broadcast.mock.calls.at(-1)?.[0] as {
      contentLayer?: { fontSize: number; textTransform: string; horizontalAlign: string }
      geometryOverlay?: string
    }
    expect(payload.contentLayer).toMatchObject({
      fontSize: 72,
      textTransform: 'capitalize',
      horizontalAlign: 'right',
    })
    expect(payload.geometryOverlay).toBe('circle')
  })

  it('uses the projected song slot snapshots when the output catches up', async () => {
    const user = userEvent.setup()
    const projectedOverridePlayer = {
      ...twoItemPlayer,
      toc: [
        twoItemPlayer.toc[0]!,
        {
          ...twoItemPlayer.toc[1]!,
          background: {
            preset: 2,
            geometry_overlay: 'triangle',
            geometry_overlay_opacity: 49,
          },
          foreground: {
            bilingual_enabled: false,
            content_layer: {
              max_lines_per_slide: 4,
              balance_slide_lines: false,
              font_size: 84,
              font_family: 'verdana',
              text_align: 'right',
              vertical_align: 'top',
              horizontal_align: 'left',
              text_shadow: 'strong',
              text_transform: 'lowercase',
              primary_text_lightness: 88,
              secondary_text_lightness: 54,
            },
          },
        },
      ],
    } as Player

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={projectedOverridePlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await user.keyboard('n')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-font-size', '60')
    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))

    expect(screen.getByTestId('preview-text')).toHaveTextContent('Second song line')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-font-size', '84')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-geometry-overlay', 'triangle')
    expect(screen.getByTestId('preview-text')).toHaveAttribute('data-geometry-overlay-opacity', '49')
  })

  it('broadcasts structured contentLines when bilingual AV is enabled', async () => {
    bilingualEnabled = true
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))
    await user.click(screen.getByRole('button', { name: 'English row' }))

    await waitFor(() => {
      expect(broadcast).toHaveBeenCalled()
    })

    const lastPayload = broadcast.mock.calls.at(-1)?.[0] as {
      content?: { type: string; contentText?: string; contentLines?: Array<{ primary: string; secondary?: string }> }
    }
    expect(lastPayload.content).toEqual({
      type: 'lyrics',
      contentText: 'Hello',
      contentLines: [{ primary: 'Hello', secondary: 'Hallo' }],
    })
  })

  it('keeps the projected output on the last selected slide when switching songs', async () => {
    const user = userEvent.setup()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={twoItemPlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))

    await waitFor(() => {
      expect(broadcast).toHaveBeenCalled()
    })

    const projectedPayload = broadcast.mock.calls.at(-1)?.[0] as {
      content?: { type: string; contentText?: string }
    }
    expect(projectedPayload.content?.contentText).toBe('Tschuess')

    broadcast.mockClear()

    await user.keyboard('n')

    expect(screen.getByText('Second Song')).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Tschuess')

    for (const call of broadcast.mock.calls) {
      const payload = call[0] as { content?: { type: string; contentText?: string } }
      expect(payload.content?.contentText).not.toBe('Second song line')
    }

    await user.click(screen.getByRole('button', { name: 'Select slide 0' }))

    await waitFor(() => {
      expect(broadcast).toHaveBeenCalled()
    })

    expect(screen.getByTestId('preview-text')).toHaveTextContent('Second song line')
    const nextPayload = broadcast.mock.calls.at(-1)?.[0] as {
      content?: { type: string; contentText?: string }
    }
    expect(nextPayload.content?.contentText).toBe('Second song line')
  })

  it('publishes absolute song, section and slide selections for the shared room player', async () => {
    const user = userEvent.setup()
    const onSharedSelectionChange = vi.fn()

    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={twoItemPlayer}
        allowNetworkFetch={false}
        onSharedSelectionChange={onSharedSelectionChange}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    expect(onSharedSelectionChange).toHaveBeenLastCalledWith(0, 1, 1, false)

    await user.keyboard('n')
    expect(screen.getByText('Second Song')).toBeInTheDocument()
    expect(onSharedSelectionChange).toHaveBeenLastCalledWith(1, 0, 0, true)
  })

  const deckPlayer = {
    index: 0,
    toc: [{ idx: 0, nr: '', title: 'Deck', id: 'media-1', liked: false }],
    items: [
      {
        type: 'media',
        id: 'media-1',
        title: 'Deck',
        content: {
          type: 'slide_deck',
          pages: [{ blob_id: 'page-a' }, { blob_id: 'page-b' }],
        },
      },
    ],
  } as Player

  const mixedPlayer = {
    index: 0,
    toc: [
      { idx: 0, nr: '1', title: 'Anchor', id: 'song-1', liked: false },
      { idx: 1, nr: '', title: 'Deck', id: 'media-1', liked: false },
    ],
    items: [
      ...player.items,
      {
        type: 'media',
        id: 'media-1',
        title: 'Deck',
        content: {
          type: 'slide_deck',
          pages: [{ blob_id: 'page-a' }, { blob_id: 'page-b' }],
        },
      },
    ],
  } as Player

  it('I3: does not show a passive warning when a page is projected with no ready output', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={player}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => {
      expect(broadcast).toHaveBeenCalled()
    })
    expect(screen.queryByText('player.av.missingOutput')).not.toBeInTheDocument()
  })

  it('projects a selected deck page as a tagged command and not through Rooms', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={deckPlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const command = broadcast.mock.calls.at(-1)?.[0] as {
      type?: string
      content?: { type: string; mediaId?: string; assetId?: string }
    }
    expect(command.type).toBe('command')
    expect(command.content).toEqual({ type: 'deck_page', mediaId: 'media-1', assetId: 'page-b' })
    expect(screen.getByTestId('preview-text')).toHaveTextContent('deck:media-1:page-b')
  })

  it('keeps the projected lyric when selecting a mixed-setlist deck TOC row', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={mixedPlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const lyricCommand = broadcast.mock.calls.at(-1)?.[0] as {
      content?: { type: string; contentText?: string }
    }
    expect(lyricCommand.content?.contentText).toBe('Tschuess')

    broadcast.mockClear()
    await user.keyboard('n')
    expect(screen.getByText('Deck')).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Tschuess')
    for (const call of broadcast.mock.calls) {
      const payload = call[0] as { content?: { type: string } }
      expect(payload.content?.type).not.toBe('deck_page')
    }
  })

  const videoPlayer = {
    index: 0,
    toc: [{ idx: 0, nr: '', title: 'Clip', id: 'media-2', liked: false }],
    items: [
      {
        type: 'media',
        id: 'media-2',
        title: 'Clip',
        content: { type: 'video', blob_id: 'v1', duration_ms: 4000, width: 1920, height: 1080 },
      },
    ],
  } as Player

  const mixedVideoPlayer = {
    index: 0,
    toc: [
      { idx: 0, nr: '1', title: 'Anchor', id: 'song-1', liked: false },
      { idx: 1, nr: '', title: 'Clip', id: 'media-2', liked: false },
    ],
    items: [
      ...player.items,
      {
        type: 'media',
        id: 'media-2',
        title: 'Clip',
        content: { type: 'video', blob_id: 'v1', duration_ms: 4000, width: 1920, height: 1080 },
      },
    ],
  } as Player

  async function helloOutput() {
    await waitFor(() => expect(projectionListener).toBeTruthy())
    act(() => {
      projectionListener?.({ type: 'hello', sessionId: 'shared', outputId: 'out-1', ready: true })
    })
  }

  it('sends the current projection when an output connects', async () => {
    const user = userEvent.setup()
    render(<PlayerAv type="setlist" id="setlist-1" player={mixedVideoPlayer} allowNetworkFetch={false} />)
    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const command = broadcast.mock.lastCall?.[0]
    broadcast.mockClear()
    await helloOutput()
    expect(broadcast).toHaveBeenCalledWith(command)
  })

  it('I4: keeps the projected lyric when selecting a mixed-setlist video TOC row', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={mixedVideoPlayer}
        allowNetworkFetch={false}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    broadcast.mockClear()
    await user.keyboard('n')
    expect(screen.getByRole('button', { name: 'player.av.play' })).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Tschuess')
    expect(screen.queryByTestId('av-projected-video')).not.toBeInTheDocument()
    for (const call of broadcast.mock.calls) {
      const payload = call[0] as { content?: { type: string } }
      expect(payload.content?.type).not.toBe('video')
    }
  })

  it('I4: warns on Play with no output and leaves projection unchanged', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={mixedVideoPlayer}
        allowNetworkFetch={false}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    broadcast.mockClear()
    await user.keyboard('n')
    await user.click(screen.getByRole('button', { name: 'player.av.play' }))
    expect(screen.getByText('player.av.missingOutputPlay')).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Tschuess')
    for (const call of broadcast.mock.calls) {
      const payload = call[0] as { content?: { type: string } }
      expect(payload.content?.type).not.toBe('video')
    }
  })

  it('I4: Play replaces the output with uploaded video and stays silent on the controller', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={videoPlayer}
        allowNetworkFetch={false}
      />,
    )
    await helloOutput()
    await user.click(screen.getByRole('button', { name: 'player.av.play' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const command = broadcast.mock.calls.at(-1)?.[0] as {
      type?: string
      content?: { type: string; mediaId?: string; assetId?: string }
      playback?: { action?: string }
    }
    expect(command.type).toBe('command')
    expect(command.content).toEqual({ type: 'video', mediaId: 'media-2', assetId: 'v1' })
    expect(command.playback?.action).toBe('play')
    expect(screen.getByTestId('preview-text')).toHaveTextContent('media:video:Clip')
    expect(screen.queryByTestId('av-projected-video')).not.toBeInTheDocument()
  })

  it('I4: pause issues a same-content playback command', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={videoPlayer}
        allowNetworkFetch={false}
      />,
    )
    await helloOutput()
    await user.click(screen.getByRole('button', { name: 'player.av.play' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    broadcast.mockClear()
    await user.click(screen.getByRole('button', { name: 'player.av.pause' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const command = broadcast.mock.calls.at(-1)?.[0] as {
      content?: { type: string }
      playback?: { action?: string }
    }
    expect(command.content?.type).toBe('video')
    expect(command.playback?.action).toBe('pause')
  })

  it('I4: Blank pauses projected video and Live restores paused rather than playing', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={videoPlayer}
        allowNetworkFetch={false}
      />,
    )
    await helloOutput()
    await user.click(screen.getByRole('button', { name: 'player.av.play' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    broadcast.mockClear()
    await user.keyboard('r')
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const blankCommand = broadcast.mock.calls.at(-1)?.[0] as {
      screenState?: string
      playback?: { action?: string }
      content?: { type: string }
    }
    expect(blankCommand.screenState).toBe('blank')
    expect(blankCommand.playback?.action).toBe('pause')
    expect(blankCommand.content?.type).toBe('video')
    broadcast.mockClear()
    await user.keyboard('r')
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const liveCommand = broadcast.mock.calls.at(-1)?.[0] as {
      screenState?: string
      playback?: { action?: string }
    }
    expect(liveCommand.screenState).toBe('live')
    expect(liveCommand.playback?.action).toBe('pause')
  })

  const youtubePlayer = {
    index: 0,
    toc: [{ idx: 0, nr: '', title: 'Clip', id: 'media-yt', liked: false }],
    items: [
      {
        type: 'media',
        id: 'media-yt',
        title: 'Clip',
        content: {
          type: 'youtube',
          video_id: 'dQw4w9WgXcQ',
          canonical_url: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
        },
      },
    ],
  } as Player

  const mixedYoutubePlayer = {
    index: 0,
    toc: [
      { idx: 0, nr: '1', title: 'Anchor', id: 'song-1', liked: false },
      { idx: 1, nr: '', title: 'Clip', id: 'media-yt', liked: false },
    ],
    items: [
      ...player.items,
      {
        type: 'media',
        id: 'media-yt',
        title: 'Clip',
        content: {
          type: 'youtube',
          video_id: 'dQw4w9WgXcQ',
          canonical_url: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
        },
      },
    ],
  } as Player

  const livestreamPlayer = {
    index: 0,
    toc: [{ idx: 0, nr: '', title: 'Stream', id: 'media-live', liked: false }],
    items: [
      {
        type: 'media',
        id: 'media-live',
        title: 'Stream',
        content: { type: 'livestream', url: 'https://example.com/live.m3u8', stream_type: 'hls' },
      },
    ],
  } as Player

  const spotifyPlayer = {
    index: 0,
    toc: [{ idx: 0, nr: '', title: 'Prelude', id: 'media-spotify', liked: false }],
    items: [
      {
        type: 'media',
        id: 'media-spotify',
        title: 'Prelude',
        content: {
          type: 'spotify',
          resource_type: 'playlist',
          spotify_id: '37i9dQZF1DXcBWIGoYBM5M',
          canonical_url: 'https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M',
        },
      },
    ],
  } as Player

  const webPlayer = {
    index: 0,
    toc: [{ idx: 0, nr: '', title: 'Bulletin', id: 'media-web', liked: false }],
    items: [
      {
        type: 'media',
        id: 'media-web',
        title: 'Bulletin',
        content: { type: 'web_page', url: 'https://example.com/bulletin' },
      },
    ],
  } as Player

  it('I5: keeps the projected lyric when selecting YouTube, livestream, or web TOC rows', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={mixedYoutubePlayer}
        allowNetworkFetch={false}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Select slide 1' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    broadcast.mockClear()
    await user.keyboard('n')
    expect(screen.getByRole('button', { name: 'player.av.play' })).toBeInTheDocument()
    expect(screen.getByTestId('preview-text')).toHaveTextContent('Tschuess')
    for (const call of broadcast.mock.calls) {
      const payload = call[0] as { content?: { type: string } }
      expect(payload.content?.type).not.toBe('youtube')
    }
  })

  it('I5: Play replaces the output with YouTube content and stays silent on the controller', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={youtubePlayer}
        allowNetworkFetch={false}
      />,
    )
    await helloOutput()
    await user.click(screen.getByRole('button', { name: 'player.av.play' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const command = broadcast.mock.calls.at(-1)?.[0] as {
      content?: { type: string; videoId?: string }
      playback?: { action?: string }
    }
    expect(command.content).toEqual({
      type: 'youtube',
      videoId: 'dQw4w9WgXcQ',
      canonicalUrl: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
    })
    expect(command.playback?.action).toBe('play')
    expect(screen.getByTestId('preview-text')).toHaveTextContent('media:youtube:Clip')
    expect(screen.queryByTestId('av-projected-youtube')).not.toBeInTheDocument()
  })

  it('I5: livestream without a DVR range does not expose seek', async () => {
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={livestreamPlayer}
        allowNetworkFetch={false}
      />,
    )
    expect(screen.getByRole('button', { name: 'player.av.play' })).toBeInTheDocument()
    expect(screen.queryByLabelText('player.av.seek')).not.toBeInTheDocument()
  })

  it('opens Spotify externally without sending playback to an output', () => {
    render(
      <PlayerAv
        type="setlist"
        id="setlist-1"
        player={spotifyPlayer}
        allowNetworkFetch={false}
      />,
    )

    const open = screen.getByRole('link', { name: 'media.actions.openSpotify' })
    expect(open).toHaveAttribute(
      'href',
      'https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M',
    )
    expect(open).toHaveAttribute('target', '_blank')
    expect(screen.getByTestId('av-spotify-panel')).toBeInTheDocument()
    expect(broadcast.mock.calls.every(([command]) => {
      const projection = command as { playback?: unknown }
      return projection.playback == null
    })).toBe(true)
  })

  it('I5: web pages require Show and warn when no output is open', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv type="setlist" id="setlist-1" player={webPlayer} allowNetworkFetch={false} />,
    )
    expect(screen.getByRole('button', { name: 'player.av.show' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'player.av.play' })).not.toBeInTheDocument()
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    const initialCommandCount = broadcast.mock.calls.length
    await user.click(screen.getByRole('button', { name: 'player.av.show' }))
    expect(screen.getByText('player.av.missingOutputShow')).toBeInTheDocument()
    expect(broadcast).toHaveBeenCalledTimes(initialCommandCount)
  })

  it('I5: Show projects a web page and Hide/Reload issue pause/restart', async () => {
    const user = userEvent.setup()
    render(
      <PlayerAv type="setlist" id="setlist-1" player={webPlayer} allowNetworkFetch={false} />,
    )
    await helloOutput()
    await user.click(screen.getByRole('button', { name: 'player.av.show' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    expect(broadcast.mock.calls.at(-1)?.[0]).toMatchObject({
      content: { type: 'web_page', url: 'https://example.com/bulletin' },
      playback: { action: 'play' },
    })
    broadcast.mockClear()
    await user.click(screen.getByRole('button', { name: 'player.av.hide' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    expect(broadcast.mock.calls.at(-1)?.[0]).toMatchObject({ playback: { action: 'pause' } })
    broadcast.mockClear()
    await user.click(screen.getByRole('button', { name: 'player.av.show' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    broadcast.mockClear()
    await user.click(screen.getByRole('button', { name: 'player.av.reload' }))
    await waitFor(() => expect(broadcast).toHaveBeenCalled())
    expect(broadcast.mock.calls.at(-1)?.[0]).toMatchObject({ playback: { action: 'restart' } })
  })
})
