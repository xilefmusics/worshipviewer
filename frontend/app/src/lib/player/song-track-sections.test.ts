import { describe, expect, it } from 'vitest'

import type { SongOutlineItem } from '@/ports/chord-engine'
import { samplerSectionsFromOutline } from '@/lib/player/song-track-sections'

function section(title: string, beats: number): SongOutlineItem {
  return { title, occurrence_index: 0, repeats: 1, beats }
}

describe('samplerSectionsFromOutline', () => {
  it('converts meter beat totals to sampler bars in section order', () => {
    expect(samplerSectionsFromOutline([
      section('Intro', 8),
      section('Verse', 16),
      section('Chorus', 12),
    ], 4, 4)).toEqual([
      { name: 'Intro', bars: 2 },
      { name: 'Verse', bars: 4 },
      { name: 'Chorus', bars: 3 },
    ])
  })

  it('uses six notated beats per 6/8 bar', () => {
    expect(samplerSectionsFromOutline([
      section('Verse', 12),
      section('Chorus', 6),
    ], 6, 8)).toEqual([
      { name: 'Verse', bars: 2 },
      { name: 'Chorus', bars: 1 },
    ])
  })

  it('uses nonempty sampler names for untitled sections', () => {
    expect(samplerSectionsFromOutline([section('  ', 4)], 4, 4)).toEqual([
      { name: 'Section 1', bars: 1 },
    ])
  })

  it('omits section timing the sampler cannot represent exactly', () => {
    expect(samplerSectionsFromOutline([
      section('Verse', 8),
      section('Bridge', 6),
    ], 4, 4)).toEqual([])
  })
})
