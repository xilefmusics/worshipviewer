import type { SongOutlineItem } from '@/ports/chord-engine'

export type SamplerTrackSection = {
  name: string
  bars: number
}

export type SamplerTrackSectionEntry = SamplerTrackSection & {
  outlineIndex: number
}

/** Convert chordlib beat totals to sampler bars, expanding each section repeat. */
export function samplerSectionsFromOutline(
  outline: readonly SongOutlineItem[],
  numerator: number,
  denominator: number,
): SamplerTrackSection[] {
  return samplerSectionEntriesFromOutline(outline, numerator, denominator)
    .map(({ name, bars }) => ({ name, bars }))
}

/** Preserve each sampler section's source outline item while expanding repeats. */
export function samplerSectionEntriesFromOutline(
  outline: readonly SongOutlineItem[],
  numerator: number,
  denominator: number,
): SamplerTrackSectionEntry[] {
  if (outline.length === 0) return []

  // The sampler supports 4/4 and 6/8. It currently treats all other meters as 4/4.
  const beatsPerBar = numerator === 6 && denominator === 8 ? 6 : 4
  const sections: SamplerTrackSectionEntry[] = []
  const barsByTitle = new Map<string, number>()

  for (const [index, section] of outline.entries()) {
    const name = section.title.trim() || `Section ${index + 1}`
    const titleKey = name.toLowerCase().replace(/\s+/g, ' ')
    const barCount = section.beats / beatsPerBar
    const repeatCount = section.repeats
    if (!Number.isSafeInteger(repeatCount) || repeatCount < 1) return []
    if (!Number.isFinite(barCount) || barCount < 0) return []

    if (barCount === 0) {
      const repeatedBars = barsByTitle.get(titleKey)
      if (repeatedBars != null) {
        for (let repeat = 0; repeat < repeatCount; repeat += 1) {
          sections.push({ name, bars: repeatedBars, outlineIndex: index })
        }
      }
      continue
    }

    const barsPerRepeat = barCount / repeatCount
    const roundedBars = Math.round(barsPerRepeat)
    if (
      barsPerRepeat < 1 ||
      Math.abs(barsPerRepeat - roundedBars) > 0.001 ||
      roundedBars > 0xffff_ffff
    ) {
      return []
    }

    for (let repeat = 0; repeat < repeatCount; repeat += 1) {
      sections.push({ name, bars: roundedBars, outlineIndex: index })
    }
    barsByTitle.set(titleKey, roundedBars)
  }

  return sections
}
