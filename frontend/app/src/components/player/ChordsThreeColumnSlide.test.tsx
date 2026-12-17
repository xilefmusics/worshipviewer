import { createEvent, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { components } from '@/api/schema'
import { ChordsThreeColumnSlide } from '@/components/player/ChordsThreeColumnSlide'
import { padPresetIndex } from '@/lib/player/audio-sample-settings'
import * as sampler from '@/lib/player/browser-sampler'
import type { ChordSongData } from '@/ports/chord-engine'
import { renderWithProviders } from '@/test/renderWithProviders'

const engineMocks = vi.hoisted(() => ({
  getChordEngine: vi.fn(),
  applyFlow: vi.fn(),
  fillSectionReferences: vi.fn(),
  renderA4SectionHtmls: vi.fn(),
}))

vi.mock('@/lib/chord-engine', () => ({
  getChordEngine: engineMocks.getChordEngine,
}))

function song(): components['schemas']['Song'] {
  return {
    id: 'song-transition-cache',
    blobs: [],
    not_a_song: false,
    owner: 'team-1',
    user_specific_addons: { liked: false },
    data: { titles: ['Transition song'], sections: [] },
  } as components['schemas']['Song']
}

beforeEach(() => {
  vi.stubGlobal('Worker', undefined)
  engineMocks.applyFlow.mockReset()
  engineMocks.fillSectionReferences.mockReset()
  engineMocks.renderA4SectionHtmls.mockReset()
  engineMocks.getChordEngine.mockReset().mockResolvedValue({
    applyFlow: engineMocks.applyFlow,
    fillSectionReferences: engineMocks.fillSectionReferences,
    renderA4SectionHtmls: engineMocks.renderA4SectionHtmls,
  })
  engineMocks.applyFlow.mockImplementation((data: ChordSongData) => data)
  engineMocks.renderA4SectionHtmls.mockReturnValue({ sections: [], css: '' })
})

afterEach(() => {
  vi.unstubAllGlobals()
})

vi.mock('@/components/player/song-track-control-context', () => ({
  useActiveSongTrackControl: () => ({ available: true, ready: true }),
}))

function wheelAt(target: Element, timeStamp: number, deltaY: number, deltaX = 0) {
  const event = createEvent.wheel(target, { clientX: 98, deltaY, deltaX, cancelable: true })
  Object.defineProperty(event, 'timeStamp', { value: timeStamp })
  fireEvent(target, event)
  expect(event.defaultPrevented).toBe(true)
}

it.each(['click', 'pad', 'guide', 'track'])('separates slider input from vertical navigation for %s', async (group) => {
  renderWithProviders(<ChordsThreeColumnSlide song={song()} chordFormat="letters" />)
  await screen.findByRole('button', { name: 'Start pad' })
  const toggle = screen.getByRole('button', { name: `Start ${group}` })
  wheelAt(toggle, 0, 100)
  const slider = screen.getByRole('slider') as HTMLInputElement
  vi.spyOn(slider, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 200, 50))
  const label = slider.closest('label')!
  fireEvent.click(label, { clientX: 50, detail: 1 })
  expect(slider.valueAsNumber).toBeCloseTo(0.25)
  wheelAt(label, 250, 1, 50)
  expect(slider.valueAsNumber).toBeCloseTo(0.5)
  fireEvent.pointerDown(label, { pointerId: 1, clientX: 100, clientY: 20 })
  fireEvent.pointerMove(label, { pointerId: 1, clientX: 150, clientY: 21 })
  fireEvent.pointerUp(label, { pointerId: 1, clientX: 150, clientY: 80 })
  expect(label).toHaveTextContent('75%')
  const touch = { pointerId: 2, pointerType: 'touch', clientX: 12 }
  const caption = label.querySelector('span')!
  fireEvent.pointerDown(caption, { ...touch, clientY: 10 })
  fireEvent.pointerMove(label, { ...touch, clientY: 30 })
  const pan = createEvent.touchMove(caption, { cancelable: true, touches: [{ clientY: 30 }] })
  fireEvent(caption, pan)
  expect(pan.defaultPrevented).toBe(true)
  fireEvent.pointerUp(label, { ...touch, clientY: 80 })
  expect(slider.valueAsNumber).toBeCloseTo(0.75)
  expect(screen.getByRole('button', { name: /^Page 2 of/ })).toHaveAttribute('aria-current', 'page')
})

it('advances once per wheel burst, including momentum across page changes and button gaps', async () => {
  renderWithProviders(<ChordsThreeColumnSlide song={song()} chordFormat="letters" />)
  const guide = await screen.findByRole('button', { name: 'Start guide' })
  const menu = guide.closest('.player-chords-three-column__audio-carousel')!
  vi.spyOn(guide, 'getBoundingClientRect').mockReturnValue(new DOMRect(100, 0, 50, 50))

  wheelAt(menu, 0, 40)
  const volume = screen.getByRole('slider', { name: 'Volume' })
  const initial = volume.getAttribute('value')
  for (let time = 20; time <= 1000; time += 20) {
    wheelAt(menu, time, 100)
    expect(volume).toBeInTheDocument()
  }
  wheelAt(menu, 1020, 2, 30)
  wheelAt(menu, 1040, -1)
  expect(volume).toHaveAttribute('value', initial)
  expect(volume).toBeInTheDocument()

  wheelAt(menu, 1240, 12)
  expect(screen.getByRole('button', { name: 'Page 2 of 2' })).toHaveAttribute('aria-current', 'page')
  wheelAt(menu, 1440, 48)
  for (const [index, delta] of [36, 27, 21, 16, 11, 6, 3, 1].entries()) {
    wheelAt(menu, 1460 + index * 20, delta)
  }
  expect(screen.getByRole('button', { name: 'Start guide' })).toBeVisible()
  wheelAt(menu, 1800, -16)
  expect(screen.getByRole('button', { name: 'Page 2 of 2' })).toHaveAttribute('aria-current', 'page')
})

it('returns to the main controls on every pad selection and only loads a different sound', async ({ onTestFinished }) => {
  const prepare = vi.spyOn(sampler, 'prepareBrowserSampler').mockResolvedValue(undefined)
  const setPad = vi.spyOn(sampler, 'setBrowserSamplerPad').mockResolvedValue(undefined)
  HTMLButtonElement.prototype.scrollIntoView = vi.fn()
  onTestFinished(() => {
    Reflect.deleteProperty(HTMLButtonElement.prototype, 'scrollIntoView')
    localStorage.removeItem('songAudioSampleSettings')
    vi.restoreAllMocks()
  })

  renderWithProviders(<ChordsThreeColumnSlide song={song()} chordFormat="letters" />)
  await screen.findByRole('button', { name: 'Start pad' })
  let time = 0
  function openSounds() {
    const pad = screen.getByRole('button', { name: 'Start pad' })
    pad.setPointerCapture = vi.fn()
    fireEvent.pointerDown(pad, { pointerId: 1, button: 0, clientY: 50 })
    fireEvent.pointerUp(pad, { pointerId: 1, clientY: 10 })
    wheelAt(screen.getByRole('slider', { name: 'Attack' }), time += 250, -100)
    wheelAt(screen.getByRole('slider'), time += 250, -100)
  }

  openSounds()
  const bright = screen.getByRole('button', { name: 'Bright', pressed: false })
  fireEvent.pointerDown(bright, { pointerId: 2, clientY: 10 })
  fireEvent.pointerUp(bright, { pointerId: 2, clientY: 40 })
  expect(screen.getByRole('slider')).toBeVisible()
  expect(setPad).not.toHaveBeenCalled()
  wheelAt(screen.getByRole('slider'), time += 250, -100)
  fireEvent.click(screen.getByRole('button', { name: 'Bright', pressed: false }))
  expect(screen.getByRole('button', { name: 'Start pad' })).toBeVisible()
  await waitFor(() => expect(setPad).toHaveBeenCalledWith(padPresetIndex('bright')))

  openSounds()
  fireEvent.click(screen.getByRole('button', { name: 'Bright', pressed: true }))
  expect(screen.getByRole('button', { name: 'Start pad' })).toBeVisible()
  expect(prepare).toHaveBeenCalledTimes(1)
  expect(setPad).toHaveBeenCalledTimes(1)
})

it('closes the key carousel when its trigger is clicked again', async () => {
  renderWithProviders(
    <ChordsThreeColumnSlide
      song={song()}
      selectedKey="Gb"
      soundingKey="Gb"
      keyChooser={{
        baseKey: 'Gb',
        transposeOptions: [],
        capoShapeKey: null,
        canResetCapo: false,
        capoShapeOptions: [],
        onSelectKey: vi.fn(),
        onSelectTransposeOffset: vi.fn(),
        onResetCapo: vi.fn(),
        onSelectCapoShape: vi.fn(),
      }}
      chordFormat="letters"
    />,
  )

  await screen.findByRole('heading', { name: 'Transition song' })
  const trigger = document.querySelector<HTMLButtonElement>(
    '.player-chords-three-column__key-trigger',
  )!
  fireEvent.click(trigger)

  const keyOption = await screen.findByTestId('key-option-D')
  const carouselPage = keyOption.closest('.player-chords-three-column__audio-carousel-page')!
  expect(trigger).toHaveAttribute('aria-expanded', 'true')
  expect(carouselPage).toHaveAttribute('aria-hidden', 'false')

  fireEvent.click(trigger)

  expect(trigger).toHaveAttribute('aria-expanded', 'false')
  expect(carouselPage).toHaveAttribute('aria-hidden', 'true')
})

it('closes the tempo carousel when its trigger is clicked again', async () => {
  renderWithProviders(
    <ChordsThreeColumnSlide song={song()} tempoBpm={78} chordFormat="letters" />,
  )

  await screen.findByRole('heading', { name: 'Transition song' })
  const trigger = document.querySelector<HTMLButtonElement>(
    '.player-chords-three-column__tempo-trigger',
  )!
  fireEvent.click(trigger)

  const carouselPage = trigger.closest('.player-chords-three-column')!.querySelector(
    '.player-chords-three-column__audio-carousel-page[aria-hidden="false"]',
  )!
  expect(trigger).toHaveAttribute('aria-expanded', 'true')

  fireEvent.click(trigger)

  expect(trigger).toHaveAttribute('aria-expanded', 'false')
  expect(carouselPage).toHaveAttribute('aria-hidden', 'true')
})

describe('ChordsThreeColumnSlide render reuse', () => {
  it('reuses a completed transition render after the panel unmounts and remounts', async () => {
    const item = song()
    const props = {
      song: item,
      flow: [{ title: 'Verse', occurrence_index: 0, repeats: 1 }],
      chordFormat: 'letters' as const,
    }

    const transitionPanel = render(<ChordsThreeColumnSlide {...props} />)
    await screen.findByRole('heading', { name: 'Transition song' })
    transitionPanel.unmount()

    render(<ChordsThreeColumnSlide {...props} />)

    expect(screen.getByRole('heading', { name: 'Transition song' })).toBeInTheDocument()
    expect(document.querySelector('.player-chords-three-column > .py-12')).toBeNull()
    await waitFor(() => expect(engineMocks.renderA4SectionHtmls).toHaveBeenCalledTimes(1))
    expect(engineMocks.applyFlow).toHaveBeenCalledTimes(1)
  })
})
