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

  it('uses one interface and keeps channel pairs on that interface', async () => {
    window.localStorage.setItem('avAudioOutputDevice', interfaceDevice.id)
    window.localStorage.setItem('songAudioOutputRoutes', JSON.stringify({
      click: { deviceId: interfaceDevice.id, channelStart: 2 },
      guide: { deviceId: speakers.id, channelStart: 4 },
    }))
    render(<AvAudioSettings />)
    await screen.findByRole('option', { name: 'Scarlett' })
    expect(screen.getAllByRole('combobox')).toHaveLength(6)
    const pair = (type: string) => screen.getByRole('combobox', {
      name: `settings.playerRoles.output.audioOutputs.channels:settings.playerRoles.output.audioOutputs.${type}`,
    })
    expect(pair('click')).toHaveValue('2')
    expect(pair('guide')).toHaveValue('0')
    await userEvent.selectOptions(pair('track'), '6')
    expect(invoke).toHaveBeenCalledWith('audio_sample_set_output_routes', {
      routes: { deviceId: interfaceDevice.id, click: 2, guide: 0, track: 6, pad: 0 },
    })
    await userEvent.selectOptions(screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioDevice' }), speakers.id)
    expect(pair('track')).toHaveValue('0')
    expect(pair('click')).toHaveValue('0')
    expect(window.localStorage.getItem('avAudioOutputDevice')).toBe(speakers.id)
  })

  it('requests microphone permission only on demand and stops capture before listing outputs', async () => {
    isTauri.mockReturnValue(false)
    const stop = vi.fn()
    const getUserMedia = vi.fn(async () => ({ getTracks: () => [{ stop }] }))
    const enumerateDevices = async () => stop.mock.calls.length
      ? [{ deviceId: 'usb', label: 'USB output', kind: 'audiooutput' }] : []
    vi.stubGlobal('navigator', { mediaDevices: { getUserMedia, enumerateDevices } })
    vi.stubGlobal('AudioContext', class {
      destination = { maxChannelCount: 2 }
      async setSinkId() {}
      close = vi.fn(async () => {})
    })
    try {
      render(<AvAudioSettings />)
      expect(getUserMedia).not.toHaveBeenCalled()
      await userEvent.click(screen.getByRole('button', { name: /audioPermission/ }))
      await screen.findByRole('option', { name: 'USB output' })
      expect(stop).toHaveBeenCalledOnce()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('switches browser outputs, probes the selected interface and restores it', async () => {
    isTauri.mockReturnValue(false)
    const usb = { kind: 'audiooutput', deviceId: 'usb', label: 'Scarlett' }
    const selectAudioOutput = vi.fn(async () => usb)
    const getUserMedia = vi.fn()
    const mediaDevices = { enumerateDevices: async () => [usb, { kind: 'audioinput', deviceId: 'mic', label: 'Mic' }], selectAudioOutput, getUserMedia }
    const previous = Object.getOwnPropertyDescriptor(navigator, 'mediaDevices')
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: mediaDevices })
    vi.stubGlobal('AudioContext', class {
      destination = { maxChannelCount: 2 }
      async setSinkId(id: string) { if (id === 'usb') this.destination.maxChannelCount = 8 }
      close = vi.fn(async () => {})
    })
    try {
      const first = render(<AvAudioSettings />)
      const device = () => screen.getByRole('combobox', { name: /audioDevice/ })
      await screen.findByRole('option', { name: 'Scarlett' })
      expect(screen.queryByRole('option', { name: 'Mic' })).toBeNull()
      await userEvent.selectOptions(device(), 'usb')
      const click = screen.getByRole('combobox', { name: /channels:.*click/ })
      await userEvent.selectOptions(click, '6')
      expect(click).toHaveValue('6')
      first.unmount()
      render(<AvAudioSettings />)
      await screen.findByRole('option', { name: 'Scarlett' })
      expect(device()).toHaveValue('usb')
      expect(screen.getByRole('combobox', { name: /channels:.*click/ })).toHaveValue('6')
      await userEvent.selectOptions(device(), 'browser')
      expect(screen.getByRole('combobox', { name: /channels:.*click/ })).toHaveValue('0')
      await userEvent.click(screen.getByRole('button', { name: /audioPick/ }))
      expect(selectAudioOutput).toHaveBeenCalledOnce()
      expect(device()).toHaveValue('usb')
      expect(getUserMedia).not.toHaveBeenCalled()
      expect(invoke).not.toHaveBeenCalled()
    } finally {
      if (previous) Object.defineProperty(navigator, 'mediaDevices', previous)
      else Reflect.deleteProperty(navigator, 'mediaDevices')
      vi.unstubAllGlobals()
    }
  })

  it('offers four browser sampler pairs on an eight-channel destination', async () => {
    isTauri.mockReturnValue(false)
    vi.stubGlobal('AudioContext', class {
      destination = { maxChannelCount: 8 }
      close = vi.fn(async () => {})
    })
    try {
      render(<AvAudioSettings />)
      const click = screen.getByRole('combobox', { name: /channels:.*click/ })
      expect(within(click).getAllByRole('option')).toHaveLength(4)
      expect(within(screen.getByRole('combobox', { name: /audioChannels/ })).getAllByRole('option')).toHaveLength(1)
      await userEvent.selectOptions(click, '6')
      expect(click).toHaveValue('6')
      expect(JSON.parse(localStorage.getItem('browserSampleOutputRoutes')!)).toEqual({ click: 6, guide: 0, track: 0, pad: 0 })
      expect(invoke).not.toHaveBeenCalled()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('shows all audio outputs with only Browser and Output 1-2 selected', () => {
    isTauri.mockReturnValue(false)
    window.localStorage.setItem('avAudioOutputDevice', interfaceDevice.id)
    window.localStorage.setItem('avAudioOutputChannelStart', '2')
    const savedSampleRoutes = JSON.stringify({ track: { deviceId: interfaceDevice.id, channelStart: 4 } })
    window.localStorage.setItem('songAudioOutputRoutes', savedSampleRoutes)

    render(<AvAudioSettings />)

    expect(screen.getByText('settings.playerRoles.output.audioOutputs.title')).toBeInTheDocument()
    expect(screen.getAllByRole('combobox')).toHaveLength(6)
    const device = screen.getByRole('combobox', { name: 'settings.playerRoles.output.audioDevice' })
    expect(device).toBeEnabled()
    expect(device).toHaveValue('browser')
    expect(within(device).getByRole('option')).toHaveTextContent('settings.playerRoles.output.audioBrowser')
    for (const output of ['media', 'click', 'pad', 'guide', 'track']) {
      const outputName = `settings.playerRoles.output.audioOutputs.${output}`
      const channelsLabel = output === 'media'
        ? 'settings.playerRoles.output.audioChannels'
        : `settings.playerRoles.output.audioOutputs.channels:${outputName}`
      const channels = screen.getByRole('combobox', { name: channelsLabel })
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
