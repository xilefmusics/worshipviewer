import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { AvAudioSettings } from '@/components/settings/AvAudioSettings'

const { invoke, isTauri } = vi.hoisted(() => ({ invoke: vi.fn(), isTauri: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string, values?: Record<string, unknown>) => values ? `${key}:${values.left}-${values.right}` : key }) }))

const speakers = { id: 'coreaudio:speakers', name: 'MacBook Pro Speakers', maxChannels: 2, isDefault: true }
const interfaceDevice = { id: 'coreaudio:interface', name: 'Scarlett', maxChannels: 8, isDefault: false }

beforeEach(() => {
  window.localStorage.clear()
  invoke.mockReset()
  invoke.mockResolvedValue([speakers, interfaceDevice])
  isTauri.mockReturnValue(true)
})

describe('AV audio settings', () => {
  it('lists native outputs and persists a selected stereo channel pair', async () => {
    render(<AvAudioSettings />)
    const device = await screen.findByRole('combobox', { name: 'settings.playerRoles.output.audioDevice' })
    await userEvent.selectOptions(device, interfaceDevice.id)
    const channels = screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioChannels' })
    await userEvent.selectOptions(channels, '2')
    expect(window.localStorage.getItem('avAudioOutputDevice')).toBe(interfaceDevice.id)
    expect(window.localStorage.getItem('avAudioOutputChannelStart')).toBe('2')
    expect(channels).toHaveValue('2')
  })

  it('shows the browser as the fixed output and keeps the stereo channel selector enabled', () => {
    isTauri.mockReturnValue(false)
    render(<AvAudioSettings />)
    const device = screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioDevice' })
    expect(device).toBeEnabled()
    expect(device).toHaveValue('browser')
    expect(device.querySelectorAll('option')).toHaveLength(1)
    expect(device.querySelector('option')).toHaveTextContent('settings.playerRoles.output.audioBrowser')
    const channels = screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioChannels' })
    expect(channels).toBeEnabled()
    expect(channels).toHaveValue('0')
    expect(channels.querySelectorAll('option')).toHaveLength(1)
    expect(channels.querySelector('option')).toHaveTextContent('settings.playerRoles.output.audioStereoPair:1-2')
    expect(invoke).not.toHaveBeenCalled()
  })

  it('keeps the stereo channel selector available while native outputs are loading', () => {
    invoke.mockReturnValue(new Promise(() => undefined))
    render(<AvAudioSettings />)
    expect(screen.getByText('settings.playerRoles.output.audioDevicesLoading')).toBeInTheDocument()
    expect(screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioChannels' })).toBeEnabled()
  })
})
