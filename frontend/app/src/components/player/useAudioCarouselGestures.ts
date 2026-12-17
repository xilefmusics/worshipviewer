import { useRef, type MouseEvent, type PointerEvent } from 'react'

const WHEEL_IDLE_MS = 140

// Keep native panning from cancelling a drag before pointerup. Leave taps alone.
function preventCarouselPan(event: TouchEvent) {
  if (event.cancelable && event.touches.length === 1) event.preventDefault()
}

type Drag = {
  id: number
  target: Element
  slider: HTMLInputElement | null
  row: HTMLElement | null
  scrollLeft: number
  x: number
  y: number
  axis?: 'horizontal' | 'vertical'
}

// Button gaps and the space exposed while a page slides are still part of the menu.
function nearestControl<T extends HTMLElement>(carousel: Element, selector: string, x: number) {
  let nearest: T | null = null
  let distance = Infinity
  for (const control of carousel.querySelectorAll<T>(selector)) {
    const { left, width } = control.getBoundingClientRect()
    const offset = Math.abs(x - left - width / 2)
    if (offset < distance) {
      nearest = control
      distance = offset
    }
  }
  return nearest
}

function sliderAt(target: Element) {
  return target.closest('label')?.querySelector<HTMLInputElement>('input[type=range]') ?? null
}

// Use the native range's bounds and step, then notify its controlled onChange handler.
function setFraction(input: HTMLInputElement, fraction: number) {
  const min = Number(input.min)
  const value = min + Math.min(1, Math.max(0, fraction)) * (Number(input.max) - min)
  const steps = Math.round((value - input.valueAsNumber) / Number(input.step))
  if (!steps) return
  if (steps < 0) input.stepDown(-steps)
  else input.stepUp(steps)
  input.dispatchEvent(new Event('input', { bubbles: true }))
}

function setFromPosition(input: HTMLInputElement, x: number) {
  const { left, width } = input.getBoundingClientRect()
  if (width) setFraction(input, (x - left) / width)
}

export function useAudioCarouselGestures(navigate: (target: Element, dy: number) => void) {
  const drag = useRef<Drag | null>(null)
  const suppressClick = useRef(false)
  const wheel = useRef({
    last: -Infinity,
    horizontal: false,
    slider: null as HTMLInputElement | null,
    fraction: 0,
  })

  function onWheel(event: WheelEvent) {
    if (!(event.target instanceof Element) || event.ctrlKey) return
    event.preventDefault()
    event.stopPropagation()
    const state = wheel.current
    const scale = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? window.innerHeight : 1
    const dx = event.deltaX * scale
    const dy = event.deltaY * scale
    const carousel = event.currentTarget as HTMLDivElement
    if (!dx && !dy) return

    // A single trackpad flick can emit hundreds of events, even after the
    // target page has changed. Only silence starts a new gesture.
    const fresh = event.timeStamp - state.last >= WHEEL_IDLE_MS
    state.last = event.timeStamp
    if (fresh) {
      state.horizontal = Math.abs(dx) > Math.abs(dy)
      state.slider = null
    }

    if (state.horizontal) {
      if (!dx) return
      const slider = sliderAt(event.target) ?? nearestControl<HTMLInputElement>(
        carousel, '[aria-hidden="false"] input[type=range]', event.clientX,
      )
      if (!slider) {
        const row = event.target.closest<HTMLElement>('.player-chords-three-column__control-panel > div')
        if (row) row.scrollLeft += dx
        return
      }
      if (fresh || state.slider !== slider) {
        state.slider = slider
        state.fraction = (slider.valueAsNumber - Number(slider.min)) / (Number(slider.max) - Number(slider.min))
      }
      state.fraction = Math.min(1, Math.max(0, state.fraction + dx / (slider.clientWidth || 200)))
      setFraction(slider, state.fraction)
      return
    }

    if (!fresh) return
    const button = event.target.closest('[data-audio-group]') ??
      nearestControl(carousel, '[aria-hidden="false"] [data-audio-group]', event.clientX)
    navigate(button ?? event.target, dy)
  }

  function onPointerDownCapture(event: PointerEvent<HTMLDivElement>) {
    if (event.button !== 0 || drag.current || !(event.target instanceof Element)) return
    suppressClick.current = false
    wheel.current.slider = null
    const target = event.target.closest('button, label') ??
      nearestControl(event.currentTarget, '[aria-hidden="false"] [data-audio-group]', event.clientX) ??
      event.currentTarget
    const slider = sliderAt(target)
    const row = event.target.closest<HTMLElement>('.player-chords-three-column__control-panel > div')
    drag.current = {
      id: event.pointerId, target, slider, row, scrollLeft: row?.scrollLeft ?? 0,
      x: event.clientX, y: event.clientY,
    }
    target.setPointerCapture?.(event.pointerId)
    if (slider) {
      event.preventDefault()
      slider.focus({ preventScroll: true })
    }
  }

  function onPointerMoveCapture(event: PointerEvent<HTMLDivElement>) {
    const active = drag.current
    if (!active || active.id !== event.pointerId) return
    const dx = event.clientX - active.x
    const dy = event.clientY - active.y
    if (!active.axis && Math.max(Math.abs(dx), Math.abs(dy)) >= 6) {
      active.axis = Math.abs(dx) > Math.abs(dy) ? 'horizontal' : 'vertical'
    }
    if (active.axis !== 'horizontal') return
    if (active.slider) setFromPosition(active.slider, event.clientX)
    else if (active.row) active.row.scrollLeft = active.scrollLeft - dx
  }

  function onPointerUpCapture(event: PointerEvent<HTMLDivElement>) {
    const active = drag.current
    if (!active || active.id !== event.pointerId) return
    onPointerMoveCapture(event)
    drag.current = null
    if (!active.axis) return
    suppressClick.current = true
    if (active.axis === 'vertical') navigate(active.target, event.clientY - active.y)
  }

  return {
    // A non-passive listener keeps wheel events from scrolling the player viewport.
    ref(node: HTMLDivElement | null) {
      if (!node) return
      node.addEventListener('wheel', onWheel, { passive: false })
      node.addEventListener('touchmove', preventCarouselPan, { passive: false })
      return () => {
        node.removeEventListener('wheel', onWheel)
        node.removeEventListener('touchmove', preventCarouselPan)
      }
    },
    onPointerDownCapture,
    onPointerMoveCapture,
    onPointerUpCapture,
    onPointerCancelCapture(event: PointerEvent<HTMLDivElement>) {
      if (drag.current?.id === event.pointerId) drag.current = null
    },
    onClickCapture(event: MouseEvent<HTMLDivElement>) {
      if (suppressClick.current && event.detail !== 0) {
        suppressClick.current = false
        event.preventDefault()
        event.stopPropagation()
        return
      }
      if (!(event.target instanceof Element)) return
      const slider = sliderAt(event.target)
      if (slider && event.detail !== 0) {
        event.preventDefault()
        setFromPosition(slider, event.clientX)
      }
    },
  }
}
