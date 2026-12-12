import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { SamplerSettings } from '@/components/settings/SamplerSettings'

const { invoke, isTauri } = vi.hoisted(() => ({ invoke: vi.fn(), isTauri: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: { requested: number; active: number }) =>
      values ? `${key} ${values.requested} ${values.active}` : key,
  }),
}))

const defaultSettings = { savedFrames: 1024, startupFrames: 1024, activeFrames: 1024 }
const input = () => screen.getByRole('combobox', { name: 'settings.sampler.bufferSize' })

beforeEach(() => {
  invoke.mockReset().mockResolvedValue(defaultSettings)
  isTauri.mockReset().mockReturnValue(true)
})

describe('sampler settings', () => {
  it('disables the browser input and gives the info button a keyboard-accessible explanation', async () => {
    isTauri.mockReturnValue(false)
    const user = userEvent.setup()
    render(<SamplerSettings />)

    expect(input()).toBeDisabled()
    expect(input()).toHaveValue('1024')
    const info = screen.getByRole('button', { name: 'settings.sampler.desktopOnly' })
    expect(info).toHaveAccessibleDescription('settings.sampler.desktopOnly')
    await user.tab()
    expect(info).toHaveFocus()
    expect(invoke).not.toHaveBeenCalled()
  })

  it('saves a desktop choice for restart and restores it when settings reopen', async () => {
    let settings = { ...defaultSettings }
    invoke.mockImplementation((command: string, args?: { frames: number }) => {
      if (command === 'audio_sample_set_buffer_frames' && args) {
        settings = { ...settings, savedFrames: args.frames }
      }
      return Promise.resolve(settings)
    })
    const { unmount } = render(<SamplerSettings />)

    await waitFor(() => expect(input()).toBeEnabled())
    expect(input()).toHaveValue('1024')
    await userEvent.selectOptions(input(), '2048')
    expect(invoke).toHaveBeenCalledWith('audio_sample_set_buffer_frames', { frames: 2048 })
    expect(await screen.findByText('settings.sampler.restartRequired')).toBeInTheDocument()
    expect(input()).toHaveValue('2048')

    unmount()
    render(<SamplerSettings />)
    expect(await screen.findByText('settings.sampler.restartRequired')).toBeInTheDocument()
    expect(input()).toHaveValue('2048')
  })

  it('reports the active fallback size and keeps the saved selection', async () => {
    invoke.mockResolvedValue({ ...defaultSettings, activeFrames: 128 })
    render(<SamplerSettings />)

    expect(await screen.findByText('settings.sampler.bufferFallback 1024 128')).toBeInTheDocument()
    expect(input()).toHaveValue('1024')
  })

  it('keeps the previous selection when a desktop save fails', async () => {
    invoke.mockImplementation((command: string) => command === 'audio_sample_set_buffer_frames'
      ? Promise.reject(new Error('write failed'))
      : Promise.resolve(defaultSettings))
    render(<SamplerSettings />)

    await waitFor(() => expect(input()).toBeEnabled())
    await userEvent.selectOptions(input(), '4096')
    expect(await screen.findByRole('alert')).toHaveTextContent('settings.sampler.saveFailed')
    expect(input()).toHaveValue('1024')
    expect(input()).toBeEnabled()
  })

  it('shows an update message when the desktop shell cannot read sampler settings', async () => {
    invoke.mockRejectedValue('Command audio_sample_buffer_settings not found')
    render(<SamplerSettings />)

    expect(await screen.findByRole('alert')).toHaveTextContent('settings.sampler.unavailable')
    expect(input()).toBeDisabled()
  })
})
