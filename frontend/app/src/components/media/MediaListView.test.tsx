import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { MediaListView } from '@/components/media/MediaListView'

const { isTauri, isOfflineMediaItemCached, subscribeOfflineMediaCache, openOfflineMediaFolder, operatingSystem, offlineMediaItemIds } = vi.hoisted(() => ({
  isTauri: vi.fn(() => false),
  isOfflineMediaItemCached: vi.fn((mediaId?: string) => mediaId === '__cached__'),
  subscribeOfflineMediaCache: vi.fn(() => () => {}),
  openOfflineMediaFolder: vi.fn(async () => {}),
  operatingSystem: { value: 'macos' },
  offlineMediaItemIds: { value: [] as string[] },
}))
const refetch = vi.fn()
const setQInput = vi.fn()
const navigate = vi.hoisted(() => vi.fn())
let queryResult: Record<string, unknown>
let offlineQueryResults: Array<Record<string, unknown>> = []

vi.mock('@tanstack/react-query', () => ({
  useQueryClient: () => ({ invalidateQueries: vi.fn() }),
  useInfiniteQuery: () => queryResult,
  useQueries: () => offlineQueryResults,
  useMutation: (options: { mutationFn?: (...args: unknown[]) => unknown; onError?: (cause: Error) => void }) => ({
    isPending: false,
    mutate: (...args: unknown[]) => {
      try {
        const result = options.mutationFn?.(...args)
        if (result instanceof Promise) void result.catch(options.onError)
      } catch (cause) {
        options.onError?.(cause as Error)
      }
    },
  }),
}))
vi.mock('@tauri-apps/api/core', () => ({ isTauri }))
vi.mock('@tanstack/react-router', () => ({ useNavigate: () => navigate }))
vi.mock('@/lib/platform', () => ({ detectOperatingSystem: () => operatingSystem.value }))
vi.mock('@/lib/native-media-cache', () => ({
  cacheOfflineMediaItem: vi.fn(async () => {}),
  getOfflineMediaItemIds: () => offlineMediaItemIds.value,
  isNativeMediaAssetUrl: (url: string) => url.startsWith('asset://'),
  isOfflineMediaItemCached,
  nativeMediaAssetUrl: () => null,
  offlineMediaAssetIds: (media: { content?: { type?: string } }) =>
    ['image', 'video', 'audio', 'slide_deck'].includes(media.content?.type ?? '') ? ['asset-1'] : [],
  openOfflineMediaFolder,
  removeOfflineMediaItem: vi.fn(async () => {}),
  subscribeOfflineMediaCache,
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, string>) =>
      key === 'media.row.openAria' && options
        ? `${options.title} ${options.kind}`
        : key,
  }),
}))
vi.mock('@/hooks/useHubSearch', () => ({ useHubSearch: () => ({ debouncedQ: '', selectedTeamId: null, setQInput }) }))
vi.mock('@/hooks/useSession', () => ({ useSession: () => ({ data: { id: 'user:guest' } }) }))
vi.mock('@/hooks/useTeamDetail', () => ({ useTeamDetail: () => ({ data: { id: 'team:1', name: 'Team', members: [{ user: { id: 'user:guest' }, role: 'guest' }] } }) }))
vi.mock('@/hooks/useWritableTeams', () => ({ useWritableTeams: () => ({ teams: [], user: { id: 'user:guest' } }) }))

beforeEach(() => {
  refetch.mockReset()
  navigate.mockReset()
  isTauri.mockReset()
  isTauri.mockReturnValue(false)
  isOfflineMediaItemCached.mockReset()
  isOfflineMediaItemCached.mockReturnValue(false)
  subscribeOfflineMediaCache.mockReset()
  subscribeOfflineMediaCache.mockReturnValue(() => {})
  openOfflineMediaFolder.mockReset()
  openOfflineMediaFolder.mockResolvedValue(undefined)
  operatingSystem.value = 'macos'
  offlineMediaItemIds.value = []
  offlineQueryResults = []
  queryResult = { data: { pages: [{ items: [], total: 0 }] }, isPending: false, isError: false, isRefetching: false, refetch, hasNextPage: false }
})

describe('MediaListView', () => {
  it('renders content-driven and unknown-safe rows accessibly without read-only actions', () => {
    queryResult.data = { pages: [{ total: 4, items: [
      { id: '1', owner: 'team:1', title: 'YouTube', content: { type: 'youtube', video_id: 'abcdefghijk', canonical_url: 'https://www.youtube.com/watch?v=abcdefghijk' } },
      { id: '2', owner: 'team:1', title: 'Video', content: { type: 'video', blob_id: 'b1', duration_ms: 1, width: 2, height: 3 } },
      { id: '3', owner: 'team:1', title: 'Deck', content: { type: 'slide_deck', pages: [{ blob_id: 'b2' }] } },
      { id: '4', owner: 'team:1', title: 'Future', content: { type: 'future' } },
    ] }] }
    render(<MediaListView />)
    expect(screen.getByRole('button', { name: /YouTube.*media.kinds.youtube/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Video.*media.kinds.video/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Deck.*media.kinds.slide_deck/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Future.*media.kinds.unknown/ })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Actions for/ })).not.toBeInTheDocument()
  })

  it.each([
    ['macos', 'media.actions.openInFinder'],
    ['windows', 'media.actions.openInFileExplorer'],
    ['linux', 'media.actions.openInFileManager'],
    ['unknown', 'media.actions.openCacheFolder'],
  ])('shows the native file-manager action for %s', async (os, actionLabel) => {
    const user = userEvent.setup()
    isTauri.mockReturnValue(true)
    isOfflineMediaItemCached.mockReturnValue(true)
    operatingSystem.value = os
    queryResult.data = { pages: [{ items: [
      { id: '1', owner: 'team:1', title: 'Video', content: { type: 'video', blob_id: 'b1', duration_ms: 1, width: 2, height: 3 } },
    ] }] }

    render(<MediaListView />)

    expect(screen.getByRole('img', { name: 'hub.actions.offlineSaved' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'media.row.actionsAria' }))
    const openAction = await screen.findByRole('menuitem', { name: actionLabel })
    expect(openAction).toBeInTheDocument()

    await user.click(openAction)
    expect(openOfflineMediaFolder).toHaveBeenCalledOnce()
  })

  it('hides offline status and file-manager action in the browser and when the media is not cached', async () => {
    isTauri.mockReturnValue(false)
    isOfflineMediaItemCached.mockReturnValue(false)
    queryResult.data = { pages: [{ items: [
      { id: '1', owner: 'team:1', title: 'Video', content: { type: 'video', blob_id: 'b1', duration_ms: 1, width: 2, height: 3 } },
    ] }] }

    render(<MediaListView />)

    expect(screen.queryByRole('img', { name: 'hub.actions.offlineSaved' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'media.row.actionsAria' })).not.toBeInTheDocument()
  })

  it('offers saving an uncached native item without showing offline status or the folder action', async () => {
    const user = userEvent.setup()
    isTauri.mockReturnValue(true)
    isOfflineMediaItemCached.mockReturnValue(false)
    queryResult.data = { pages: [{ items: [
      { id: '1', owner: 'team:1', title: 'Video', content: { type: 'video', blob_id: 'b1', duration_ms: 1, width: 2, height: 3 } },
    ] }] }

    render(<MediaListView />)

    expect(screen.queryByRole('img', { name: 'hub.actions.offlineSaved' })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'media.row.actionsAria' }))
    expect(await screen.findByRole('menuitem', { name: 'media.actions.cacheOfflineCopy' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'media.actions.openInFinder' })).not.toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'media.actions.openInFileExplorer' })).not.toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'media.actions.openInFileManager' })).not.toBeInTheDocument()
  })

  it('renders empty and error/retry states', async () => {
    const user = userEvent.setup()
    const { rerender } = render(<MediaListView />)
    expect(screen.getByText('media.list.empty')).toBeInTheDocument()
    queryResult = { ...queryResult, isError: true }
    rerender(<MediaListView />)
    expect(screen.getByText('media.list.error')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'hub.error.retry' }))
    expect(refetch).toHaveBeenCalledOnce()
  })

  it('offers independent background and offline filters', async () => {
    const user = userEvent.setup()
    isTauri.mockReturnValue(true)
    const { rerender } = render(<MediaListView />)
    const backgroundFilter = screen.getByRole('button', { name: 'media.list.backgroundOnly' })
    const offlineFilter = screen.getByRole('button', { name: 'media.list.offlineOnly' })
    expect(screen.getByRole('group', { name: 'media.list.filtersAria' })).toBeInTheDocument()
    expect(backgroundFilter).toHaveAttribute('aria-pressed', 'false')
    expect(offlineFilter).toHaveAttribute('aria-pressed', 'false')

    await user.click(backgroundFilter)
    expect(navigate).toHaveBeenCalledWith({
      to: '/media',
      search: { is_background: 'true', offline_only: undefined },
    })
    rerender(<MediaListView backgroundOnly />)
    expect(screen.getByRole('button', { name: 'media.list.backgroundOnly' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'media.list.offlineOnly' })).toHaveAttribute('aria-pressed', 'false')

    await user.click(screen.getByRole('button', { name: 'media.list.offlineOnly' }))
    expect(navigate).toHaveBeenLastCalledWith({
      to: '/media',
      search: { is_background: 'true', offline_only: 'true' },
    })
    rerender(<MediaListView backgroundOnly offlineOnly />)
    expect(screen.getByRole('button', { name: 'media.list.backgroundOnly' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'media.list.offlineOnly' })).toHaveAttribute('aria-pressed', 'true')

    await user.click(screen.getByRole('button', { name: 'media.list.backgroundOnly' }))
    expect(navigate).toHaveBeenLastCalledWith({
      to: '/media',
      search: { is_background: undefined, offline_only: 'true' },
    })
  })

  it('shows cached media in offline mode and combines the background filter', () => {
    isTauri.mockReturnValue(true)
    offlineMediaItemIds.value = ['saved-background', 'saved-video', 'partial-item']
    isOfflineMediaItemCached.mockImplementation((mediaId) => mediaId !== 'partial-item')
    offlineQueryResults = [
      {
        data: { id: 'saved-background', owner: 'team:1', title: 'Saved background', is_background: true, content: { type: 'image', blob_id: 'image-1' } },
        isPending: false,
        isError: false,
      },
      {
        data: { id: 'saved-video', owner: 'team:1', title: 'Saved video', is_background: false, content: { type: 'video', blob_id: 'video-1', duration_ms: 1, width: 2, height: 3 } },
        isPending: false,
        isError: false,
      },
      {
        data: { id: 'partial-item', owner: 'team:1', title: 'Partial item', is_background: true, content: { type: 'audio', blob_id: 'audio-1' } },
        isPending: false,
        isError: false,
      },
    ]

    render(<MediaListView backgroundOnly offlineOnly />)

    expect(screen.getByRole('button', { name: /Saved background/ })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Saved video/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Partial item/ })).not.toBeInTheDocument()
  })
})
