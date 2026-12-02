import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { ConnectedDevicesSettings } from '@/components/sessions/SessionsListView'

const { deleteRequest, invalidateQueries, removeQueries } = vi.hoisted(() => ({
  deleteRequest: vi.fn(),
  invalidateQueries: vi.fn(),
  removeQueries: vi.fn(),
}))

const sessions = [
  {
    id: 'session-current',
    user: { id: 'user-1', email: 'singer@example.com' },
    created_at: '2024-01-01T00:00:00Z',
    expires_at: '2030-01-01T00:00:00Z',
    client_info: {
      browser: 'Firefox',
      operating_system: 'Linux',
      device_type: 'desktop',
    },
  },
  {
    id: 'session-legacy',
    user: { id: 'user-1', email: 'singer@example.com' },
    created_at: '2024-01-01T00:00:00Z',
    expires_at: '2030-01-01T00:00:00Z',
    client_info: null,
  },
]

vi.mock('@tanstack/react-query', () => ({
  useQueryClient: () => ({ invalidateQueries, removeQueries }),
  useMutation: (options: {
    mutationFn: (id: string) => Promise<void>
    onSuccess?: (data: void, id: string) => void
  }) => ({
    isPending: false,
    isError: false,
    mutateAsync: async (id: string) => {
      await options.mutationFn(id)
      options.onSuccess?.(undefined, id)
    },
  }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key}:${JSON.stringify(options)}` : key,
  }),
}))

vi.mock('@/api/client', () => ({
  api: {
    DELETE: (...args: unknown[]) => deleteRequest(...args),
  },
}))

vi.mock('@/hooks/useCurrentSessionCredential', () => ({
  useCurrentSessionCredential: () => ({
    data: { id: 'session-current' },
    isSuccess: true,
  }),
}))

vi.mock('@/hooks/use-online', () => ({ useOnline: () => true }))

vi.mock('@/hooks/useSessionsList', () => ({
  useSessionsList: () => ({
    data: { pages: [{ items: sessions }] },
    error: null,
    isPending: false,
    isFetchingNextPage: false,
    hasNextPage: false,
    fetchNextPage: vi.fn(),
    refetch: vi.fn(),
  }),
}))

vi.mock('@/hooks/useSessionsMetrics', () => ({
  useSessionsMetrics: (ids: string[]) => Object.fromEntries(ids.map((id) => [id, {
    isPending: false,
    isError: false,
    metrics: { last_used_at: null },
  }])),
}))

vi.mock('@/context/HubScrollContainerContext', () => ({
  useHubScrollContainerRef: () => ({ current: null }),
}))

vi.mock('@/lib/browser-apis', () => ({ observeElementIntersection: () => vi.fn() }))
vi.mock('@/lib/sso-session-cookie', () => ({ readSsoSessionIdFromDocumentCookie: () => null }))

beforeEach(() => {
  deleteRequest.mockReset().mockResolvedValue({ error: undefined, response: { ok: true, status: 204 } })
  invalidateQueries.mockReset()
  removeQueries.mockReset()
})

describe('ConnectedDevicesSettings', () => {
  it('displays saved native and iOS information for another session', () => {
    sessions[1]!.client_info = { browser: 'Native', operating_system: 'iOS', device_type: 'tablet' }
    try {
      render(<ConnectedDevicesSettings />)
      expect(screen.getByText('sessions.browser: about.nativePlatform')).toBeInTheDocument()
      expect(screen.getByText('sessions.operatingSystem: about.operatingSystems.ios')).toBeInTheDocument()
      expect(screen.getByText('sessions.clientOnOs:{"client":"sessions.nativeApp","os":"about.operatingSystems.ios"}')).toBeInTheDocument()
    } finally {
      sessions[1]!.client_info = null
    }
  })

  it('uses the available device type when client details are missing', () => {
    sessions[1]!.client_info = { browser: '', operating_system: '', device_type: 'tablet' }
    try {
      render(<ConnectedDevicesSettings />)
      expect(screen.getByText('sessions.deviceType.tablet')).toBeInTheDocument()
    } finally {
      sessions[1]!.client_info = null
    }
  })
  it('shows parsed device details, session duration, current device, and legacy fallback', () => {
    render(<ConnectedDevicesSettings />)

    expect(screen.getByText('sessions.connectedDevicesTitle')).toBeInTheDocument()
    expect(screen.getByText('sessions.clientOnOs:{"client":"Firefox","os":"Linux"}')).toBeInTheDocument()
    expect(screen.getByText('sessions.deviceType.unknown')).toBeInTheDocument()
    expect(screen.getByText('sessions.thisDevice')).toBeInTheDocument()
    const browser = screen.getByText('sessions.browser: Firefox')
    const operatingSystem = screen.getByText('sessions.operatingSystem: Linux')
    const duration = screen.getAllByText(/sessions.openFor:/)[0]!
    const started = screen.getAllByText(/sessions.started:/)[0]!
    const expires = screen.getAllByText(/sessions.expires:/)[0]!
    expect(browser).toHaveClass('text-xs')
    expect(operatingSystem).toHaveClass('text-xs')
    expect(duration).toHaveClass('text-xs')
    expect(started).toHaveClass('text-xs')
    expect(expires).toHaveClass('text-xs')
    expect(browser.compareDocumentPosition(operatingSystem) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(screen.getByText('sessions.browser: sessions.unknownValue')).toBeInTheDocument()
    expect(screen.getAllByText(/sessions.openFor:/)).toHaveLength(2)
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument()
    expect(screen.getByText('sessions.thisDevice').closest('li'))
      .not.toHaveClass('border-[var(--color-primary)]/40')
  })

  it('confirms and disconnects the selected session', async () => {
    const user = userEvent.setup()
    render(<ConnectedDevicesSettings />)

    await user.click(screen.getAllByRole('button', { name: 'sessions.disconnect' })[0]!)
    expect(screen.getByText('sessions.disconnectTitle')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'sessions.disconnectConfirm' }))

    await waitFor(() => expect(deleteRequest).toHaveBeenCalledWith(
      '/api/v1/users/me/sessions/{id}',
      { params: { path: { id: 'session-current' } } },
    ))
  })
})
