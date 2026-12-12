import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { AvAudioSettings } from '@/components/settings/AvAudioSettings'

const { invoke, isTauri } = vi.hoisted(() => ({ invoke: vi.fn(), isTauri: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke, isTauri }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) => {
      if (values?.output) return `${key}:${values.output}`
      if (values?.left) return `${key}:${values.left}-${values.right}`
      return key
    },
  }),
}))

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

  it('shows all audio outputs with only Browser and Output 1-2 selected', () => {
    isTauri.mockReturnValue(false)
    window.localStorage.setItem('avAudioOutputDevice', interfaceDevice.id)
    window.localStorage.setItem('avAudioOutputChannelStart', '2')
    const savedSampleRoutes = JSON.stringify({ track: { deviceId: interfaceDevice.id, channelStart: 4 } })
    window.localStorage.setItem('songAudioOutputRoutes', savedSampleRoutes)

    render(<AvAudioSettings />)

    expect(screen.getByText('settings.playerRoles.output.audioOutputs.title')).toBeInTheDocument()
    expect(screen.getAllByRole('combobox')).toHaveLength(10)
    for (const output of ['media', 'click', 'pad', 'guide', 'track']) {
      const outputName = `settings.playerRoles.output.audioOutputs.${output}`
      const deviceLabel = output === 'media'
        ? 'settings.playerRoles.output.audioDevice'
        : `settings.playerRoles.output.audioOutputs.device:${outputName}`
      const channelsLabel = output === 'media'
        ? 'settings.playerRoles.output.audioChannels'
        : `settings.playerRoles.output.audioOutputs.channels:${outputName}`
      const device = screen.getByRole('combobox', { name: deviceLabel })
      const channels = screen.getByRole('combobox', { name: channelsLabel })
      expect(device).toBeEnabled()
      expect(device).toHaveValue('browser')
      expect(within(device).getByRole('option')).toHaveTextContent('settings.playerRoles.output.audioBrowser')
      expect(channels).toBeEnabled()
      expect(channels).toHaveValue('0')
      expect(within(channels).getByRole('option')).toHaveTextContent('settings.playerRoles.output.audioStereoPair:1-2')
    }

    expect(window.localStorage.getItem('avAudioOutputDevice')).toBe(interfaceDevice.id)
    expect(window.localStorage.getItem('avAudioOutputChannelStart')).toBe('2')
    expect(window.localStorage.getItem('songAudioOutputRoutes')).toBe(savedSampleRoutes)
    expect(invoke).not.toHaveBeenCalled()
  })

  it('keeps the stereo channel selector available while native outputs are loading', () => {
    invoke.mockReturnValue(new Promise(() => undefined))
    render(<AvAudioSettings />)
    expect(screen.getByText('settings.playerRoles.output.audioDevicesLoading')).toBeInTheDocument()
    expect(screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioChannels' })).toBeEnabled()
  })
})
