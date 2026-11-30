import { describe, expect, it } from 'vitest'

import {
  avSessionStorageKey,
  readAvSessionState,
  writeAvSessionState,
  type SavedAvSessionState,
} from '@/lib/player/av-session-state'

function memoryStorage(): Pick<Storage, 'getItem' | 'setItem'> {
  const values = new Map<string, string>()
  return {
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
  }
}

describe('AV session state persistence', () => {
  it('loads the previous selection format with defaults for added state', () => {
    const storage = memoryStorage()
    storage.setItem(
      avSessionStorageKey('setlist', 'setlist-1'),
      JSON.stringify({ itemIndex: '2', slideIndex: 3, screenState: 'blackout' }),
    )

    expect(readAvSessionState('setlist', 'setlist-1', storage)).toMatchObject({
      itemIndex: 2,
      slideIndex: 3,
      screenState: 'blackout',
      timerItems: [],
      selectedTimerId: null,
      livePlayback: null,
      controllerVolume: 1,
      controllerMuted: false,
      controllerLoop: false,
    })
  })

  it('round trips projected slides, countdowns, and transport settings', () => {
    const storage = memoryStorage()
    const state: SavedAvSessionState = {
      itemIndex: 2,
      slideIndex: 3,
      screenState: 'live',
      projected: { itemIndex: 1, slideIndex: 4, screenState: 'live' },
      timerItems: [{
        id: 'timer-1',
        audio: { mediaId: 'audio-1', assetId: 'asset-1', title: 'Countdown audio' },
        durationSeconds: 90,
        endsAtMs: 1_800_000_000_000,
      }],
      selectedTimerId: 'timer-1',
      livePlayback: { action: 'pause', volume: 0.5, muted: true, loop: false, positionMs: 1500 },
      controllerVolume: 0.5,
      controllerMuted: true,
      controllerLoop: false,
    }

    writeAvSessionState('setlist', 'setlist-1', state, storage)

    expect(readAvSessionState('setlist', 'setlist-1', storage)).toEqual(state)
  })
})
