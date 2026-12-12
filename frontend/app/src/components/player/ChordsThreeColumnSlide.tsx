import type { components } from '@/api/schema'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { useHideChordsPreference } from '@/hooks/useHideChordsPreference'
import { observeElementResize } from '@/lib/browser-apis'
import { layoutChordSpacing } from '@/lib/player/chord-html-spacing'
import {
  chordSectionRenderKey,
  getCachedChordSections,
  renderChordSections,
  type ChordSectionRenderRequest,
} from '@/lib/player/chord-section-render'
import { scopeChordlibPageCss } from '@/lib/chord-page-css'
import {
  columnWidthInMultiColumnLayout,
  fontScaleForMultiColumnPlayer,
  PLAYER_CHORD_SONG_BASE_FONT_SIZE_MULTIPLIER,
  scaledColumnTypography,
} from '@/lib/chord-a4-scale'
import { chordFormatToRepresentation, type ChordFormatPreference } from '@/lib/chord-format'
import { getChordEngine } from '@/lib/chord-engine'
import type { ChordSongData, SongFlowItem, SongOutlineItem } from '@/ports/chord-engine'
import type { PlayerOverflowStyle } from '@/lib/player/effective-scroll-type'
import { formatPlayedKeyOffset } from '@/lib/player/transpose-key'
import {
  getBrowserSamplerPlayback,
  jumpBrowserSamplerToSection,
  type BrowserPlaybackSnapshot,
} from '@/lib/player/browser-sampler'
import { samplerSectionEntriesFromOutline } from '@/lib/player/song-track-sections'
import {
  songArtistForLanguage,
  songTitleForLanguage,
} from '@/lib/setlist-song-links'
import { cn } from '@/lib/utils'

import './player-chords.css'
import './player-chords-three-column.css'
import {
  arePackedColumnsEqual,
  isPackedColumnsValid,
  measureStackedSectionHeights,
  packSectionsIntoFixedColumns,
  packSectionsIntoColumnsWithOverflow,
  scrollModeNeedsVerticalScroll,
  shiftOverflowSection,
} from './chords-three-column-pack'

type Song = components['schemas']['Song']

type RenderState =
  | { status: 'loading' }
  | { status: 'ready'; sections: string[]; css: string }
  | { status: 'error'; message: string }

const LOADING_RENDER_STATE: RenderState = { status: 'loading' }

type ColumnSection = {
  html: string
  preview: boolean
}

function hasSectionBodyContent(section: ColumnSection): boolean {
  return section.html
    .replace(/<span class="keyword">[\s\S]*?<\/span>/i, '')
    .replace(/<[^>]*>/g, ' ')
    .replace(/\(\s*repeat(?:\s+\d+\s*x)?\s*\)/gi, ' ')
    .replace(/&nbsp;|&#160;|&#xA0;/gi, ' ')
    .trim().length > 0
}

type SectionJumpTarget = {
  sectionIndices: number[]
  title: string
}

function previousContentSectionIndex(
  sections: readonly ColumnSection[] | null,
  targets: readonly (SectionJumpTarget | null)[],
  activeIndex: number,
): number {
  if (!sections || activeIndex < 0) return -1
  const activeSection = sections[activeIndex]
  const activeTitle = targets[activeIndex]?.title
  if (!activeSection || !activeTitle || hasSectionBodyContent(activeSection)) return -1
  const activeTitleIdentity = sectionTitleIdentity({ title: activeTitle })

  for (let index = activeIndex - 1; index >= 0; index -= 1) {
    const section = sections[index]
    const target = targets[index]
    if (
      section &&
      !section.preview &&
      target &&
      sectionTitleIdentity({ title: target.title }) === activeTitleIdentity &&
      hasSectionBodyContent(section)
    ) {
      return index
    }
  }
  return -1
}

type ChordsThreeColumnSlideProps = {
  song: Song
  flow?: readonly SongFlowItem[] | null
  displayKey?: string | null
  soundingKey?: string | null
  selectedKey?: string | null
  capoFret?: number | null
  showTransposeControls?: boolean
  transposeOffset?: number | null
  languageIndex?: number | null
  nextSong?: Song | null
  nextFlow?: readonly SongFlowItem[] | null
  nextDisplayKey?: string | null
  nextSoundingKey?: string | null
  nextSelectedKey?: string | null
  nextCapoFret?: number | null
  nextTransposeOffset?: number | null
  nextLanguageIndex?: number | null
  chordFormat: ChordFormatPreference
  columnCount?: 1 | 2 | 3
  overflowStyle?: PlayerOverflowStyle
  expandSections?: boolean
  fillParent?: boolean
  fontScale?: number
}

const COLUMN_GAP_PX = 24 // 1.5rem — keep in sync with player-chords-three-column.css
const CONTENT_HOST_SELECTOR = '.player-chords-three-column__content'

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

function songLanguageTagAt(songData: ChordSongData, languageIndex: number | null | undefined): string | null {
  if (languageIndex == null) return null
  const languages = songData.languages
  if (!Array.isArray(languages)) return null
  const value = languages[languageIndex]
  return typeof value === 'string' && value.trim() ? value.trim() : null
}

function songSubtitleLine(songData: ChordSongData, language?: string | null): string {
  const subtitle =
    typeof songData.subtitle === 'string' ? songData.subtitle.trim() : ''
  const artist = songArtistForLanguage(songData as Record<string, unknown>, language)
  if (subtitle && artist) return `${subtitle} | ${artist}`
  return subtitle || artist
}

type SongMetaLines = {
  keyLine: string | null
  tempoLine: string | null
}

type SongMetaLabels = {
  keyPrefix: string
  capoLabel: string
  transposeLabel: string
  showTransposeControls: boolean
}

function songMetaLines(
  songData: ChordSongData,
  displayKey: string | null | undefined,
  soundingKey: string | null | undefined,
  selectedKey: string | null | undefined,
  capoFret: number | null | undefined,
  transposeOffset: number | null | undefined,
  labels: SongMetaLabels,
): SongMetaLines {
  const key = selectedKey ?? soundingKey ?? displayKey
  const keyLine = key
    ? labels.showTransposeControls && transposeOffset != null && transposeOffset !== 0
      ? `${labels.keyPrefix} ${key} · ${labels.transposeLabel} ${formatPlayedKeyOffset(transposeOffset)}`
      : capoFret != null
        ? `${labels.keyPrefix} ${key} · ${labels.capoLabel} ${capoFret}`
      : `${labels.keyPrefix} ${key}`
    : null
  const tempo = songData.tempo
  const time = songData.time
  const tempoNum = typeof tempo === 'number' && Number.isFinite(tempo) ? tempo : null
  const timePair =
    Array.isArray(time) &&
    time.length >= 2 &&
    typeof time[0] === 'number' &&
    typeof time[1] === 'number'
      ? ([time[0], time[1]] as [number, number])
      : null

  let tempoLine: string | null = null
  if (tempoNum != null && timePair != null) {
    tempoLine = `${tempoNum} BPM in ${timePair[0]}/${timePair[1]}`
  } else if (tempoNum != null) {
    tempoLine = `${tempoNum} BPM`
  } else if (timePair != null) {
    tempoLine = `${timePair[0]}/${timePair[1]}`
  }

  return { keyLine, tempoLine }
}

function useMultiColumnSongRender(
  song: Song | null | undefined,
  songData: ChordSongData | undefined,
  flow: readonly SongFlowItem[] | null | undefined,
  displayKey: string | null | undefined,
  capoFret: number | null | undefined,
  languageIndex: number | null | undefined,
  chordFormat: ChordFormatPreference,
  hideChords: boolean,
  expandSections: boolean,
  renderPass: number,
): RenderState {
  const representation = useMemo(() => chordFormatToRepresentation(chordFormat), [chordFormat])
  const request = useMemo<ChordSectionRenderRequest | null>(
    () =>
      songData
        ? {
            songData,
            flow,
            key: displayKey,
            capo: capoFret,
            language: languageIndex,
            representation,
            hideChords,
            expandSections,
          }
        : null,
    [capoFret, displayKey, expandSections, flow, hideChords, languageIndex, representation, songData],
  )
  const renderKey = request ? chordSectionRenderKey(request) : ''
  const localRenderKey = `${renderKey}:${renderPass}`
  const cachedRender = request ? getCachedChordSections(request) : undefined
  const [renderCache, setRenderCache] = useState<{ key: string; state: RenderState }>({
    key: '',
    state: { status: 'loading' },
  })

  useEffect(() => {
    if (!song || !request) return

    let cancelled = false
    void renderChordSections(request).then(
      (page) => {
        if (cancelled) return
        setRenderCache({
          key: localRenderKey,
          state: { status: 'ready', sections: page.sections, css: page.css },
        })
      },
      (e: unknown) => {
        if (cancelled) return
        const message = e instanceof Error ? e.message : String(e)
        setRenderCache({ key: localRenderKey, state: { status: 'error', message } })
      },
    )
    return () => {
      cancelled = true
    }
  }, [localRenderKey, request, song])

  if (!song || !songData) {
    return LOADING_RENDER_STATE
  }
  if (cachedRender) return { status: 'ready', ...cachedRender }
  if (renderCache.key !== localRenderKey) return LOADING_RENDER_STATE
  return renderCache.state
}

function previewHeadingHtml(
  song: Song,
  displayKey?: string | null,
  soundingKey?: string | null,
  selectedKey?: string | null,
  capoFret?: number | null,
  transposeOffset?: number | null,
  languageIndex?: number | null,
  labels?: SongMetaLabels,
): string {
  const songData = song.data as ChordSongData
  const language = songLanguageTagAt(songData, languageIndex)
  const title = escapeHtml(songTitleForLanguage(songData as Record<string, unknown>, language))
  const subtitle = songSubtitleLine(songData, language)
  const meta = songMetaLines(
    songData,
    displayKey,
    soundingKey,
    selectedKey,
    capoFret,
    transposeOffset,
    labels ?? {
      keyPrefix: 'Key',
      capoLabel: 'Capo',
      transposeLabel: 'Transpose',
      showTransposeControls: false,
    },
  )
  const metaParts = [meta.keyLine, meta.tempoLine].filter(Boolean)
  const metaLine = metaParts.length > 0 ? escapeHtml(metaParts.join(' · ')) : null

  let html = `<p class="player-chords-three-column__preview-section player-chords-three-column__preview-heading"><strong>${title}</strong>`
  if (subtitle) {
    html += `<br><span class="player-chords-three-column__preview-subtitle">${escapeHtml(subtitle)}</span>`
  }
  if (metaLine) {
    html += `<br><span class="player-chords-three-column__preview-meta">${metaLine}</span>`
  }
  html += '</p>'

  return html
}

function buildColumnSections(
  currentSections: string[],
  nextSong: Song | null | undefined,
  nextDisplayKey: string | null | undefined,
  nextSoundingKey: string | null | undefined,
  nextSelectedKey: string | null | undefined,
  nextCapoFret: number | null | undefined,
  nextTransposeOffset: number | null | undefined,
  nextLanguageIndex: number | null | undefined,
  nextSections: string[],
  labels: SongMetaLabels,
): ColumnSection[] {
  const sections: ColumnSection[] = currentSections.map((html) => ({ html, preview: false }))

  if (nextSong && nextSections.length > 0) {
    sections.push({
      html: previewHeadingHtml(
        nextSong,
        nextDisplayKey,
        nextSoundingKey,
        nextSelectedKey,
        nextCapoFret,
        nextTransposeOffset,
        nextLanguageIndex,
        labels,
      ),
      preview: true,
    })
    for (const section of nextSections) {
      sections.push({
        html: `<div class="player-chords-three-column__preview-section">${section}</div>`,
        preview: true,
      })
    }
  }

  return sections
}

function availableColumnViewportSize(columnArea: HTMLElement): { width: number; height: number } {
  return {
    width: columnArea.clientWidth,
    height: columnArea.clientHeight,
  }
}

/** Scroll mode uses a flow-positioned column area; size from the padded scroll viewport. */
function scrollModeColumnViewportSize(scrollEl: HTMLElement): { width: number; height: number } {
  const style = getComputedStyle(scrollEl)
  const padTop = Number.parseFloat(style.paddingTop) || 0
  const padBottom = Number.parseFloat(style.paddingBottom) || 0
  const padLeft = Number.parseFloat(style.paddingLeft) || 0
  const padRight = Number.parseFloat(style.paddingRight) || 0
  return {
    width: scrollEl.clientWidth - padLeft - padRight,
    height: scrollEl.clientHeight - padTop - padBottom,
  }
}

function buildCombinedColumnCss(
  currentCss: string,
  nextRenderState: RenderState,
  includeNextPreview: boolean,
): string {
  let css = scopeChordlibPageCss(currentCss, CONTENT_HOST_SELECTOR)
  if (
    includeNextPreview &&
    nextRenderState.status === 'ready' &&
    nextRenderState.css
  ) {
    css += `\n${scopeChordlibPageCss(nextRenderState.css, CONTENT_HOST_SELECTOR)}`
  }
  css += `
${CONTENT_HOST_SELECTOR} .columns {
  font-size: inherit;
  line-height: inherit;
}`
  return css
}

function renderColumnSection(
  section: ColumnSection | undefined,
  index: number,
  playNext?: {
    label: string
    disabled: boolean
    queued: boolean
    onClick: () => void
  },
  active = false,
  iteration?: { current: number; total: number },
  loop?: {
    label: string
    looping: boolean
    onClick: () => void
  },
  context = false,
) {
  if (!section) return null
  const iterationBadge = iteration
    ? `<span class="player-chords-three-column__iteration">(${iteration.current}/${iteration.total})</span>`
    : ''
  const html = playNext || iterationBadge || loop
    ? section.html.replace(
        /<span class="keyword">[\s\S]*?<\/span>/i,
        (title) => {
          const queuedIcon = playNext?.queued
            ? '<span class="player-chords-three-column__queued-icon" aria-hidden="true">▶</span>'
            : ''
          const sectionTitleButton = playNext
            ? `<button type="button" class="player-chords-three-column__section-title-button" data-player-section-title="true" aria-label="${escapeHtml(playNext.label)}" title="${escapeHtml(playNext.label)}" aria-pressed="${playNext.queued}" aria-current="${active ? 'true' : 'false'}"${playNext.disabled ? ' disabled' : ''}>${queuedIcon}${title}</button>`
            : title
          const sectionLoopButton = loop
            ? `<button type="button" class="player-chords-three-column__section-loop-button${loop.looping ? ' player-chords-three-column__section-loop-button--active' : ''}" data-player-section-loop="true" aria-label="${escapeHtml(loop.label)}" title="${escapeHtml(loop.label)}" aria-pressed="${loop.looping}"><svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m17 2 4 4-4 4"/><path d="M3 11V9a3 3 0 0 1 3-3h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v2a3 3 0 0 1-3 3H4"/></svg></button>`
            : ''
          return `${sectionTitleButton}${iterationBadge}${sectionLoopButton}`
        },
      )
    : section.html

  return (
    <div
      key={index}
      className={cn(
        'player-chords-three-column__section',
        active && 'player-chords-three-column__section--playing',
        context && 'player-chords-three-column__section--playing-context',
      )}
      data-section-index={index}
      onClick={(event) => {
        const target = event.target
        if (!(target instanceof Element)) return
        const loopButton = target.closest<HTMLButtonElement>('[data-player-section-loop]')
        if (loopButton && !event.currentTarget.contains(loopButton)) return
        if (loopButton) {
          loop?.onClick()
          return
        }
        const button = target.closest<HTMLButtonElement>('[data-player-section-title]')
        if (!button || button.disabled || !event.currentTarget.contains(button)) return
        playNext?.onClick()
      }}
    >
      <div dangerouslySetInnerHTML={{ __html: html }} />
    </div>
  )
}

function sectionTitleIdentity(section: Pick<SongFlowItem, 'title'>): string {
  return section.title.trim().toLocaleLowerCase().replace(/\s+/g, ' ')
}

function sectionIdentity(section: Pick<SongFlowItem, 'title' | 'occurrence_index'>): string {
  return `${sectionTitleIdentity(section)}:${section.occurrence_index}`
}

function sectionJumpTargets(
  sourceOutline: readonly SongOutlineItem[],
  displayedOutline: readonly SongOutlineItem[],
  numerator: number,
  denominator: number,
): Array<SectionJumpTarget | null> {
  const sourceIndicesByIdentity = new Map<string, number[]>()
  const sourceIndicesByTitle = new Map<string, number[]>()
  sourceOutline.forEach((section, index) => {
    const identity = sectionIdentity(section)
    const indices = sourceIndicesByIdentity.get(identity) ?? []
    indices.push(index)
    sourceIndicesByIdentity.set(identity, indices)

    const title = sectionTitleIdentity(section)
    const titleIndices = sourceIndicesByTitle.get(title) ?? []
    titleIndices.push(index)
    sourceIndicesByTitle.set(title, titleIndices)
  })

  const entriesByOutlineIndex = new Map<number, number[]>()
  samplerSectionEntriesFromOutline(sourceOutline, numerator, denominator).forEach((entry, index) => {
    const indices = entriesByOutlineIndex.get(entry.outlineIndex) ?? []
    indices.push(index)
    entriesByOutlineIndex.set(entry.outlineIndex, indices)
  })

  const displayedOccurrences = new Map<string, number>()
  const mappedDisplayedSections = displayedOutline.map((section, index) => {
    const identity = sectionIdentity(section)
    const exactSourceIndices = sourceIndicesByIdentity.get(identity)
    const occurrenceIdentity = exactSourceIndices?.length ? identity : `title:${sectionTitleIdentity(section)}`
    const sourceIndices = exactSourceIndices?.length
      ? exactSourceIndices
      : sourceIndicesByTitle.get(sectionTitleIdentity(section))
    if (!sourceIndices?.length) return null
    const occurrence = displayedOccurrences.get(occurrenceIdentity) ?? 0
    displayedOccurrences.set(occurrenceIdentity, occurrence + 1)
    const sourceIndex = sourceIndices[Math.min(occurrence, sourceIndices.length - 1)]
    return {
      sourceIndex,
      title: section.title.trim() || `Section ${index + 1}`,
    }
  })

  const displayedIndicesBySourceIndex = new Map<number, number[]>()
  mappedDisplayedSections.forEach((section, index) => {
    if (!section) return
    const indices = displayedIndicesBySourceIndex.get(section.sourceIndex) ?? []
    indices.push(index)
    displayedIndicesBySourceIndex.set(section.sourceIndex, indices)
  })

  return mappedDisplayedSections.map((section, index) => {
    if (!section) return null
    const samplerIndices = entriesByOutlineIndex.get(section.sourceIndex)
    if (!samplerIndices?.length) return null
    const displayedIndices = displayedIndicesBySourceIndex.get(section.sourceIndex) ?? []
    const occurrence = displayedIndices.indexOf(index)
    const start = displayedIndices.length > 1
      ? Math.floor(occurrence * samplerIndices.length / displayedIndices.length)
      : 0
    const end = displayedIndices.length > 1
      ? Math.floor((occurrence + 1) * samplerIndices.length / displayedIndices.length)
      : samplerIndices.length
    const sectionIndices = samplerIndices.slice(start, end)
    if (sectionIndices.length === 0) return null
    return { sectionIndices, title: section.title }
  })
}

function columnTypographyStyle(columnLayout: {
  fontSizePx: number
  lineHeightPx: number
}): { fontSize: string; lineHeight: string } {
  return {
    fontSize: `${columnLayout.fontSizePx}px`,
    lineHeight: `${columnLayout.lineHeightPx}px`,
  }
}

export function ChordsThreeColumnSlide({
  song,
  flow,
  displayKey,
  soundingKey = displayKey,
  selectedKey = soundingKey,
  capoFret = null,
  showTransposeControls = false,
  transposeOffset = null,
  languageIndex,
  nextSong,
  nextFlow,
  nextDisplayKey,
  nextSoundingKey,
  nextSelectedKey,
  nextCapoFret,
  nextTransposeOffset,
  nextLanguageIndex,
  chordFormat,
  columnCount = 3,
  overflowStyle = 'scroll',
  expandSections = false,
  fillParent = false,
  fontScale = 1,
}: ChordsThreeColumnSlideProps) {
  const { t } = useTranslation()
  const hideChords = useHideChordsPreference()
  const nativeAudio = isTauri()
  const effectiveFontScale = fontScale * PLAYER_CHORD_SONG_BASE_FONT_SIZE_MULTIPLIER
  const viewportRef = useRef<HTMLDivElement>(null)
  const columnAreaRef = useRef<HTMLDivElement>(null)
  const measureRef = useRef<HTMLDivElement>(null)
  const rowRef = useRef<HTMLDivElement>(null)
  const [renderPass, setRenderPass] = useState(0)
  const [columnLayoutCache, setColumnLayoutCache] = useState<{
    key: string
    layout: {
      fontSizePx: number
      lineHeightPx: number
      columnWidthPx: number
      columnHeightPx: number
    }
  } | null>(null)
  const [packedColumnsCache, setPackedColumnsCache] = useState<{
    key: string
    columns: number[][]
    needsVerticalScroll: boolean
  } | null>(null)
  const [samplerPlayback, setSamplerPlayback] = useState<BrowserPlaybackSnapshot>(() =>
    getBrowserSamplerPlayback(),
  )
  const [sectionJumpErrorSongId, setSectionJumpErrorSongId] = useState<string | null>(null)
  const [queuedSection, setQueuedSection] = useState<{
    songId: string
    displayIndex: number
    trackIndex: number
    hasLeftTrackIndex: boolean
    requestId: string
  } | null>(null)
  const [loopedSection, setLoopedSectionState] = useState<{
    songId: string
    displayIndex: number
    trackIndices: number[]
    requestId: string
  } | null>(null)
  const [sectionJumpSnapshot, setSectionJumpSnapshot] = useState<{
    songData: ChordSongData
    flow: readonly SongFlowItem[] | null | undefined
    sections: readonly string[]
    targets: Array<SectionJumpTarget | null>
  } | null>(null)

  const showNextPreview = nextSong != null
  const songData = song.data as ChordSongData
  const renderState = useMultiColumnSongRender(
    song,
    songData,
    flow,
    displayKey,
    capoFret,
    languageIndex,
    chordFormat,
    hideChords,
    expandSections,
    renderPass,
  )
  const nextSongData = nextSong?.data as ChordSongData | undefined
  const nextRenderState = useMultiColumnSongRender(
    nextSong,
    nextSongData,
    nextFlow,
    nextDisplayKey,
    nextCapoFret,
    nextLanguageIndex,
    chordFormat,
    hideChords,
    expandSections,
    0,
  )
  const nextPreviewRenderState = showNextPreview ? nextRenderState : null

  const jumpToSamplerSection = useCallback(async (sectionIndex: number) => {
    if (nativeAudio) {
      await invoke('audio_sample_jump_to_section', { sectionIndex })
    } else {
      jumpBrowserSamplerToSection(sectionIndex)
    }
  }, [nativeAudio])

  useEffect(() => {
    let active = true
    const updateSnapshot = (snapshot: BrowserPlaybackSnapshot) => {
      setSamplerPlayback(snapshot)
      setQueuedSection((current) => {
        if (!current) return null
        if (current.songId !== song.id) return null
        if (!snapshot.track) return null
        const trackIndex = snapshot.trackSectionIndex ?? null
        if (trackIndex == null) return current
        if (trackIndex === current.trackIndex) {
          return current.hasLeftTrackIndex ? null : current
        }
        return current.hasLeftTrackIndex ? current : { ...current, hasLeftTrackIndex: true }
      })

      const currentLoop = loopedSection
      const currentTrackIndex = snapshot.trackSectionIndex ?? null
      const loopStartIndex = currentLoop?.trackIndices[0]
      const loopEndIndex = currentLoop?.trackIndices.at(-1)
      if (
        currentLoop?.songId === song.id &&
        snapshot.track &&
        currentTrackIndex != null &&
        loopEndIndex != null &&
        currentTrackIndex === loopEndIndex &&
        loopStartIndex != null
      ) {
        void jumpToSamplerSection(loopStartIndex).catch(() => {
          if (active && loopedSection?.requestId === currentLoop.requestId) {
            setLoopedSectionState(null)
            setSectionJumpErrorSongId(song.id)
          }
        })
      }
    }
    const refresh = () => {
      if (!nativeAudio) {
        updateSnapshot(getBrowserSamplerPlayback())
        return
      }
      void invoke<BrowserPlaybackSnapshot>('audio_sample_state')
        .then((snapshot) => {
          if (active) updateSnapshot(snapshot)
        })
        .catch(() => {})
    }
    refresh()
    const timer = window.setInterval(refresh, 400)
    return () => {
      active = false
      window.clearInterval(timer)
    }
  }, [jumpToSamplerSection, loopedSection, nativeAudio, song.id])

  const renderedSections = renderState.status === 'ready' ? renderState.sections : null
  useEffect(() => {
    if (!renderedSections) return

    let active = true
    void getChordEngine().then((engine) => {
      const sourceOutline = engine.songOutline(songData)
      let displayedSong = songData
      if (flow?.length) {
        try {
          displayedSong = engine.applyFlow(structuredClone(songData), [...flow])
        } catch {
          // Match chord rendering: an invalid custom flow falls back to source order.
        }
      }
      const displayedOutline = engine.songOutline(displayedSong)
      const time = songData.time
      const numerator = Array.isArray(time) && typeof time[0] === 'number' ? time[0] : 4
      const denominator = Array.isArray(time) && typeof time[1] === 'number' ? time[1] : 4
      const targets = sectionJumpTargets(
        sourceOutline,
        displayedOutline,
        numerator,
        denominator,
      ).slice(0, renderedSections.length)
      while (targets.length < renderedSections.length) targets.push(null)
      if (active) setSectionJumpSnapshot({ songData, flow, sections: renderedSections, targets })
    }).catch(() => {
      if (active) {
        setSectionJumpSnapshot({
          songData,
          flow,
          sections: renderedSections,
          targets: Array.from({ length: renderedSections.length }, () => null),
        })
      }
    })
    return () => {
      active = false
    }
  }, [flow, renderedSections, songData])

  const sectionJumpTargetsForRender =
    sectionJumpSnapshot?.songData === songData &&
    sectionJumpSnapshot.flow === flow &&
    sectionJumpSnapshot.sections === renderedSections
      ? sectionJumpSnapshot.targets
      : []
  const activeTrackSectionIndex = samplerPlayback.track
    ? samplerPlayback.trackSectionIndex ?? null
    : null
  const activeSectionIndex = activeTrackSectionIndex == null
    ? -1
    : sectionJumpTargetsForRender.findIndex(
        (target) => target?.sectionIndices.includes(activeTrackSectionIndex),
      )
  const activeSectionTarget = activeSectionIndex >= 0
    ? sectionJumpTargetsForRender[activeSectionIndex]
    : null

  const queueSamplerSection = useCallback((displayIndex: number, trackIndex: number) => {
    const requestId = `${Date.now()}-${Math.random()}`
    setSectionJumpErrorSongId(null)
    if (
      loopedSection &&
      (loopedSection.songId !== song.id || loopedSection.displayIndex !== displayIndex)
    ) {
      setLoopedSectionState(null)
    }
    setQueuedSection({
      songId: song.id,
      displayIndex,
      trackIndex,
      hasLeftTrackIndex: activeTrackSectionIndex == null || activeTrackSectionIndex !== trackIndex,
      requestId,
    })
    void jumpToSamplerSection(trackIndex).catch(() => {
      setQueuedSection((current) => current?.requestId === requestId ? null : current)
      setSectionJumpErrorSongId(song.id)
    })
  }, [activeTrackSectionIndex, jumpToSamplerSection, loopedSection, song.id])

  const language = useMemo(() => songLanguageTagAt(songData, languageIndex), [songData, languageIndex])
  const title = useMemo(
    () => songTitleForLanguage(songData as Record<string, unknown>, language),
    [songData, language],
  )
  const subtitle = useMemo(() => songSubtitleLine(songData, language), [songData, language])
  const metaLabels = useMemo<SongMetaLabels>(
    () => ({
      keyPrefix: t('player.songKeyPrefix'),
      capoLabel: t('player.capo.label'),
      transposeLabel: t('player.transpose.short'),
      showTransposeControls,
    }),
    [showTransposeControls, t],
  )
  const meta = useMemo(
    () => songMetaLines(songData, displayKey, soundingKey, selectedKey, capoFret, transposeOffset, metaLabels),
    [songData, displayKey, soundingKey, selectedKey, capoFret, transposeOffset, metaLabels],
  )

  const retry = useCallback(() => {
    setRenderPass((n) => n + 1)
  }, [])

  const columnSections = useMemo((): ColumnSection[] | null => {
    if (renderState.status !== 'ready') return null
    const nextSections =
      nextPreviewRenderState?.status === 'ready' ? nextPreviewRenderState.sections : []
    return buildColumnSections(
      renderState.sections,
      showNextPreview ? nextSong : undefined,
      nextDisplayKey,
      nextSoundingKey,
      nextSelectedKey,
      nextCapoFret,
      nextTransposeOffset,
      nextLanguageIndex,
      nextSections,
      metaLabels,
    )
  }, [
    renderState,
    showNextPreview,
    nextSong,
    nextDisplayKey,
    nextSoundingKey,
    nextSelectedKey,
    nextCapoFret,
    nextTransposeOffset,
    nextLanguageIndex,
    nextPreviewRenderState,
    metaLabels,
  ])
  const previousContentSection = previousContentSectionIndex(
    columnSections,
    sectionJumpTargetsForRender,
    activeSectionIndex,
  )

  const combinedColumnCss = useMemo(() => {
    if (renderState.status !== 'ready') return ''
    return buildCombinedColumnCss(
      renderState.css,
      nextPreviewRenderState ?? LOADING_RENDER_STATE,
      showNextPreview,
    )
  }, [renderState, nextPreviewRenderState, showNextPreview])

  const layoutKey =
    renderState.status === 'ready' && renderState.sections.length > 0
      ? `${columnCount}:${renderState.sections.length}:${fontScale}`
      : null
  const columnLayout =
    layoutKey && columnLayoutCache?.key === layoutKey ? columnLayoutCache.layout : null
  const packingContextKey =
    layoutKey && columnLayout && columnSections
      ? `${layoutKey}:${columnSections.length}:${columnLayout.columnWidthPx}:${columnLayout.columnHeightPx}:${columnLayout.fontSizePx}:${overflowStyle}`
      : null
  const packedColumns =
    packingContextKey && packedColumnsCache?.key === packingContextKey
      ? packedColumnsCache.columns
      : null
  const needsVerticalScroll =
    overflowStyle === 'scroll' && packedColumnsCache?.key === packingContextKey
      ? packedColumnsCache.needsVerticalScroll
      : false

  useLayoutEffect(() => {
    if (!layoutKey) return

    const columnAreaEl = columnAreaRef.current
    if (!columnAreaEl) return

    const updateLayout = () => {
      const scrollEl = viewportRef.current
      const { width, height } =
        overflowStyle === 'scroll' && scrollEl
          ? scrollModeColumnViewportSize(scrollEl)
          : availableColumnViewportSize(columnAreaEl)
      if (width <= 0 || height <= 0) return

      const columnWidth = columnWidthInMultiColumnLayout(
        width,
        columnCount,
        COLUMN_GAP_PX,
        0,
      )
      const scale = fontScaleForMultiColumnPlayer(columnWidth)
      if (scale == null) return

      const typography = scaledColumnTypography(scale, effectiveFontScale)
      setColumnLayoutCache((prev) => {
        if (
          prev?.key === layoutKey &&
          prev.layout.fontSizePx === typography.fontSizePx &&
          prev.layout.lineHeightPx === typography.lineHeightPx &&
          prev.layout.columnWidthPx === columnWidth &&
          prev.layout.columnHeightPx === Math.floor(height)
        ) {
          return prev
        }
        return {
          key: layoutKey,
          layout: {
            ...typography,
            columnWidthPx: columnWidth,
            columnHeightPx: Math.floor(height),
          },
        }
      })
    }

    updateLayout()
    const cleanups = [observeElementResize(columnAreaEl, updateLayout)]
    if (viewportRef.current) cleanups.push(observeElementResize(viewportRef.current, updateLayout))
    return () => cleanups.forEach((cleanup) => cleanup())
  }, [
    layoutKey,
    columnCount,
    renderState.status,
    columnSections?.length,
    overflowStyle,
    effectiveFontScale,
  ])

  useLayoutEffect(() => {
    if (!columnLayout || !columnSections) return

    const roots = [measureRef.current, rowRef.current].filter(
      (root): root is HTMLDivElement => root != null,
    )
    if (roots.length === 0) return

    let active = true
    let scheduled = false
    const layout = () => {
      if (active) roots.forEach(layoutChordSpacing)
    }
    const scheduleLayout = () => {
      if (scheduled) return
      scheduled = true
      requestAnimationFrame(() => {
        scheduled = false
        layout()
      })
    }

    layout()
    window.addEventListener('resize', scheduleLayout)
    if (document.fonts?.ready) void document.fonts.ready.then(scheduleLayout)

    return () => {
      active = false
      window.removeEventListener('resize', scheduleLayout)
    }
  }, [columnLayout, columnSections, combinedColumnCss, effectiveFontScale, packedColumns])

  useLayoutEffect(() => {
    if (!packingContextKey || !columnLayout || !columnSections) return

    const measureEl = measureRef.current
    if (!measureEl) return

    const measureAndPack = () => {
      const sectionEls = measureEl.querySelectorAll('[data-section-index]')
      if (sectionEls.length !== columnSections.length) return

      const heights = measureStackedSectionHeights(measureEl)
      if (heights.length !== columnSections.length || heights.some((height) => height <= 0)) return

      const columns =
        overflowStyle === 'scroll'
          ? packSectionsIntoFixedColumns(heights, columnLayout.columnHeightPx, columnCount)
          : packSectionsIntoColumnsWithOverflow(heights, columnLayout.columnHeightPx)
      const nextNeedsVerticalScroll =
        overflowStyle === 'scroll' &&
        scrollModeNeedsVerticalScroll(heights, columns, columnLayout.columnHeightPx)
      setPackedColumnsCache((prev) => {
        if (
          prev?.key === packingContextKey &&
          arePackedColumnsEqual(prev.columns, columns) &&
          prev.needsVerticalScroll === nextNeedsVerticalScroll
        ) {
          return prev
        }
        return {
          key: packingContextKey,
          columns,
          needsVerticalScroll: nextNeedsVerticalScroll,
        }
      })
    }

    measureAndPack()
    void document.fonts.ready.then(measureAndPack)

    return observeElementResize(measureEl, measureAndPack)
  }, [packingContextKey, columnLayout, columnSections, combinedColumnCss, overflowStyle, columnCount])

  useLayoutEffect(() => {
    if (overflowStyle === 'scroll') return
    if (!columnLayout || !packedColumns || !columnSections || !packingContextKey) return
    if (!isPackedColumnsValid(packedColumns, columnSections.length)) return

    const measureEl = measureRef.current
    const rowEl = rowRef.current
    if (!measureEl || !rowEl) return

    const columnEls = rowEl.querySelectorAll('.player-chords-three-column__column')
    if (columnEls.length === 0) return

    const heights = measureStackedSectionHeights(measureEl)
    if (heights.length !== columnSections.length || heights.some((height) => height <= 0)) return

    let columns = packedColumns.map((column) => [...column])
    let changed = false

    for (let pass = 0; pass < columnSections.length; pass++) {
      let shifted = false
      for (let columnIndex = 0; columnIndex < columnEls.length; columnIndex++) {
        const columnEl = columnEls[columnIndex] as HTMLElement
        const domOverflow = columnEl.scrollHeight > columnLayout.columnHeightPx + 1
        const measuredHeight =
          columns[columnIndex]?.reduce((sum, sectionIndex) => sum + heights[sectionIndex], 0) ?? 0
        const heightOverflow = measuredHeight > columnLayout.columnHeightPx

        if (!domOverflow && !heightOverflow) continue
        if (columns[columnIndex]?.length <= 1) continue

        const nextColumns = shiftOverflowSection(columns, columnIndex)
        if (!nextColumns) continue
        columns = nextColumns
        changed = true
        shifted = true
        break
      }
      if (!shifted) break
    }

    if (changed && !arePackedColumnsEqual(columns, packedColumns)) {
      setPackedColumnsCache({
        key: packingContextKey,
        columns,
        needsVerticalScroll: scrollModeNeedsVerticalScroll(
          heights,
          columns,
          columnLayout.columnHeightPx,
        ),
      })
    }
  }, [columnLayout, packedColumns, combinedColumnCss, columnSections, packingContextKey, overflowStyle])

  const layoutReady =
    columnLayout != null &&
    packedColumns != null &&
    columnSections != null &&
    isPackedColumnsValid(packedColumns, columnSections.length)

  return (
    <div
      data-player-chord-surface
      className={cn(
        'player-chord-song-surface player-chords-three-column',
        overflowStyle === 'scroll' && 'player-chords-three-column--scroll',
        overflowStyle === 'scroll' && layoutReady && !needsVerticalScroll && 'player-chords-three-column--fits',
        'h-full min-h-0 w-full',
        fillParent && 'flex-1',
      )}
      style={{ '--player-chord-song-font-scale': effectiveFontScale } as CSSProperties}
    >
      {sectionJumpErrorSongId === song.id ? (
        <span role="alert" className="sr-only">{t('player.sectionQueueFailed')}</span>
      ) : null}
      {renderState.status === 'loading' ? (
        <p className="py-12 text-center text-sm text-[var(--color-muted-foreground)]">{t('common.load')}</p>
      ) : null}

      {renderState.status === 'error' ? (
        <div className="flex flex-col items-center gap-3 px-4 py-10 text-center">
          <p className="text-sm text-[var(--color-danger)]" role="alert">
            {t('player.chordsRenderFailed')}
          </p>
          <p className="max-w-md text-xs text-[var(--color-muted-foreground)]">{renderState.message}</p>
          <Button type="button" variant="outline" size="sm" onClick={retry}>
            {t('hub.error.retry')}
          </Button>
        </div>
      ) : null}

      {renderState.status === 'ready' ? (
        <>
          <header className="player-chords-three-column__header">
            <div className="min-w-0">
              <h1 className="player-chords-three-column__title">{title}</h1>
              {subtitle ? <p className="player-chords-three-column__subtitle">{subtitle}</p> : null}
            </div>
            {meta.keyLine || meta.tempoLine ? (
              <div className="player-chords-three-column__meta">
                {meta.keyLine ? <p className="player-chords-three-column__meta-line">{meta.keyLine}</p> : null}
                {meta.tempoLine ? (
                  <p className="player-chords-three-column__meta-line">{meta.tempoLine}</p>
                ) : null}
              </div>
            ) : null}
          </header>
          {combinedColumnCss ? (
            <style dangerouslySetInnerHTML={{ __html: combinedColumnCss }} />
          ) : null}
          {renderState.sections.length === 0 ? (
            <p className="player-chords-three-column__empty">{t('player.threeColumnEmpty')}</p>
          ) : columnSections ? (
            <div
              ref={viewportRef}
              className={cn(
                'player-chords-three-column__scroll',
                overflowStyle === 'scroll' &&
                  needsVerticalScroll &&
                  'player-chords-three-column__scroll--scrollable',
              )}
            >
              <div ref={columnAreaRef} className="player-chords-three-column__column-area">
                {columnLayout ? (
                  <div
                    ref={measureRef}
                    className="player-chords-three-column__measure player-chords-three-column__content"
                    style={{
                      width: `${columnLayout.columnWidthPx}px`,
                      ...columnTypographyStyle(columnLayout),
                    }}
                    aria-hidden
                  >
                    {columnSections.map((section, index) => renderColumnSection(section, index))}
                  </div>
                ) : null}
                {layoutReady && columnLayout && packedColumns ? (
                  <div
                    ref={rowRef}
                    className="player-chords-three-column__row"
                    style={{
                      gap: `${COLUMN_GAP_PX}px`,
                      height:
                        overflowStyle === 'scroll' ? 'auto' : `${columnLayout.columnHeightPx}px`,
                      minHeight:
                        overflowStyle === 'scroll' && needsVerticalScroll
                          ? `${columnLayout.columnHeightPx}px`
                          : undefined,
                      ...columnTypographyStyle(columnLayout),
                    }}
                  >
                    {packedColumns.map((sectionIndices, columnIndex) => (
                      <div
                        key={columnIndex}
                        className="player-chords-three-column__column player-chords-three-column__content"
                        style={{
                          width: `${columnLayout.columnWidthPx}px`,
                          height:
                            overflowStyle === 'scroll'
                              ? 'auto'
                              : `${columnLayout.columnHeightPx}px`,
                          minHeight:
                            overflowStyle === 'scroll' && needsVerticalScroll
                              ? `${columnLayout.columnHeightPx}px`
                              : undefined,
                        }}
                      >
                        {sectionIndices.map((sectionIndex) => {
                          const section = columnSections[sectionIndex]
                          const target = !section?.preview
                            ? sectionJumpTargetsForRender[sectionIndex]
                            : null
                          const iterationIndex = target?.sectionIndices.indexOf(
                            activeTrackSectionIndex ?? -1,
                          ) ?? -1
                          const iteration =
                            target != null &&
                            activeSectionTarget === target &&
                            iterationIndex >= 0 &&
                            target.sectionIndices.length > 1
                              ? {
                                  current: iterationIndex + 1,
                                  total: target.sectionIndices.length,
                                }
                              : undefined
                          const isPlayingSection =
                            samplerPlayback.track && sectionIndex === activeSectionIndex
                          const isPlayingContextSection =
                            samplerPlayback.track && sectionIndex === previousContentSection
                          const isLoopingSection =
                            loopedSection?.songId === song.id &&
                            loopedSection.displayIndex === sectionIndex
                          return renderColumnSection(
                            section,
                            sectionIndex,
                            section?.preview || !samplerPlayback.track
                              ? undefined
                              : {
                                  label: t('player.playSectionNext', {
                                    section: target?.title ?? `Section ${sectionIndex + 1}`,
                                  }),
                                  disabled: !target,
                                  queued:
                                    queuedSection?.songId === song.id &&
                                    queuedSection.displayIndex === sectionIndex,
                                  onClick: () => {
                                    const trackIndex = target?.sectionIndices[0]
                                    if (trackIndex != null) queueSamplerSection(sectionIndex, trackIndex)
                                  },
                                },
                            isPlayingSection,
                            iteration,
                            isPlayingSection && target
                              ? {
                                  label: t(
                                    isLoopingSection
                                      ? 'player.stopLoopingSection'
                                      : 'player.loopSection',
                                    { section: target.title },
                                  ),
                                  looping: isLoopingSection,
                                  onClick: () => {
                                    setSectionJumpErrorSongId(null)
                                    if (isLoopingSection) {
                                      const loopEndIndex = loopedSection?.trackIndices.at(-1)
                                      if (
                                        loopedSection?.songId === song.id &&
                                        loopEndIndex != null &&
                                        activeTrackSectionIndex === loopEndIndex
                                      ) {
                                        void jumpToSamplerSection(loopEndIndex + 1).catch(() => {
                                          setSectionJumpErrorSongId(song.id)
                                        })
                                      }
                                      setLoopedSectionState(null)
                                      return
                                    }
                                    setLoopedSectionState({
                                      songId: song.id,
                                      displayIndex: sectionIndex,
                                      trackIndices: [...target.sectionIndices],
                                      requestId: `${Date.now()}-${Math.random()}`,
                                    })
                                  },
                                }
                              : undefined,
                            isPlayingContextSection,
                          )
                        })}
                      </div>
                    ))}
                  </div>
                ) : null}
              </div>
            </div>
          ) : null}
        </>
      ) : null}
    </div>
  )
}
