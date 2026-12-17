import type { components } from '@/api/schema'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { motion, useReducedMotion } from 'motion/react'
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from 'react'
import { useTranslation } from 'react-i18next'

import { useAudioCarouselGestures } from './useAudioCarouselGestures'
import { Button } from '@/components/ui/button'
import { useGuideTrackLinkPreference } from '@/hooks/useGuideTrackLinkPreference'
import { useHideChordsPreference } from '@/hooks/useHideChordsPreference'
import { useActiveSongTrackControl } from '@/components/player/song-track-control-context'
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
import { MUSICAL_KEYS } from '@/lib/setlist-editor-constants'
import { useAudioMixSettings } from '@/lib/player/audio-mix-settings'
import {
  PAD_PRESET_IDS,
  padPresetIndex,
  useAudioSampleSettings,
  type ClickMode,
} from '@/lib/player/audio-sample-settings'
import {
  getBrowserSamplerPlayback,
  jumpBrowserSamplerToSection,
  prepareBrowserSampler,
  setBrowserSamplerPad,
  setBrowserSamplerPadAttack,
  setBrowserSamplerPadBrightness,
  setBrowserSamplerPadRelease,
  setBrowserSamplerClickMode,
  subscribeBrowserSamplerSections,
  setBrowserSamplerMix,
  toggleBrowserSampler,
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

export type PlayerKeyChooserControls = {
  baseKey: string | null
  transposeOptions: readonly { offset: number; key: string }[]
  capoShapeKey: string | null
  canResetCapo: boolean
  capoShapeOptions: readonly { key: string; fret: number }[]
  onSelectKey: (key: string | null) => void
  onSelectTransposeOffset: (offset: number) => void
  onResetCapo: () => void
  onSelectCapoShape: (key: string) => void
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
  keyChooser?: PlayerKeyChooserControls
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
  tempoBpm?: number
  onTempoChange?: (bpm: number) => void
}

const COLUMN_GAP_PX = 24 // 1.5rem — keep in sync with player-chords-three-column.css
const CONTENT_HOST_SELECTOR = '.player-chords-three-column__content'

type AudioControlView =
  | 'root'
  | 'key-selection'
  | 'capo-selection'
  | 'transpose-selection'
  | 'click-modes'
  | 'click-volume'
  | 'pad-sounds'
  | 'pad-volume'
  | 'guide-track-link'
  | 'guide-volume'
  | 'track-volume'
  | 'pad-brightness'
  | 'pad-envelope'
  | 'tempo-bpm'
type AudioControlPageView = Exclude<AudioControlView, 'root'>

type AudioControlGroup = 'click' | 'pad' | 'guide' | 'track' | 'key' | 'tempo'
type VolumeToggleChannel = 'guide' | 'track'

type AudioPanelDirection = 'up' | 'down'

const AUDIO_CONTROL_VIEWS: Record<AudioControlGroup, readonly AudioControlView[]> = {
  click: ['click-volume', 'click-modes', 'root'],
  pad: ['pad-volume', 'pad-sounds', 'pad-brightness', 'pad-envelope', 'root'],
  guide: ['guide-volume', 'guide-track-link', 'root'],
  track: ['track-volume', 'guide-track-link', 'root'],
  key: ['key-selection', 'capo-selection', 'root'],
  tempo: ['tempo-bpm', 'root'],
}

function audioPanelOffsets(direction: AudioPanelDirection) {
  switch (direction) {
    case 'up':
      return { enter: { x: 0, y: '100%' }, exit: { x: 0, y: '-100%' } }
    case 'down':
      return { enter: { x: 0, y: '-100%' }, exit: { x: 0, y: '100%' } }
  }
}

function revealSelectedAudioOption(button: HTMLButtonElement | null) {
  const scroller = button?.parentElement
  if (!button || !scroller) return
  const buttonRect = button.getBoundingClientRect()
  const scrollerRect = scroller.getBoundingClientRect()
  if (buttonRect.left < scrollerRect.left) {
    scroller.scrollLeft += buttonRect.left - scrollerRect.left
  } else if (buttonRect.right > scrollerRect.right) {
    scroller.scrollLeft += buttonRect.right - scrollerRect.right
  }
}

function centerSelectedKeyOption(button: HTMLButtonElement | null) {
  const scroller = button?.parentElement
  if (!button || !scroller) return
  const buttonRect = button.getBoundingClientRect()
  const scrollerRect = scroller.getBoundingClientRect()
  const centeredScrollLeft =
    scroller.scrollLeft +
    buttonRect.left +
    buttonRect.width / 2 -
    (scrollerRect.left + scroller.clientWidth / 2)
  scroller.scrollLeft = Math.max(
    0,
    Math.min(scroller.scrollWidth - scroller.clientWidth, centeredScrollLeft),
  )
}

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
  tempoOverride?: number,
): SongMetaLines {
  const key = selectedKey ?? soundingKey ?? displayKey
  const keyLine = key
    ? labels.showTransposeControls && transposeOffset != null && transposeOffset !== 0
      ? `${labels.keyPrefix} ${key} · ${labels.transposeLabel} ${formatPlayedKeyOffset(transposeOffset)}`
      : capoFret != null
        ? `${labels.keyPrefix} ${key} · ${labels.capoLabel} ${capoFret}`
      : `${labels.keyPrefix} ${key}`
    : null
  const tempo = tempoOverride ?? songData.tempo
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
  keyChooser,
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
  tempoBpm,
  onTempoChange,
}: ChordsThreeColumnSlideProps) {
  const { t } = useTranslation()
  const reduceMotion = useReducedMotion()
  const hideChords = useHideChordsPreference()
  const nativeAudio = isTauri()
  const trackControls = useActiveSongTrackControl()
  const [guideTrackLinked, setGuideTrackLinked] = useGuideTrackLinkPreference()
  const { mix, setMix } = useAudioMixSettings()
  const { settings: sampleSettings, update: updateSampleSettings } = useAudioSampleSettings()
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
  const [audioControlView, setAudioControlView] = useState<AudioControlView>('click-volume')
  const [audioControlGroup, setAudioControlGroup] = useState<AudioControlGroup>('click')
  const [audioPanelOpen, setAudioPanelOpen] = useState(false)
  const [audioPanelDirection, setAudioPanelDirection] = useState<AudioPanelDirection>('down')
  const [linkedPlaybackPending, setLinkedPlaybackPending] = useState(false)
  const audioPanelRef = useRef<HTMLDivElement>(null)
  const controlViewsForGroup = (group: AudioControlGroup) => {
    if (group === 'key' && !showTransposeControls) return AUDIO_CONTROL_VIEWS.key
    if (group === 'key') return ['key-selection', 'transpose-selection', 'root'] as const
    return AUDIO_CONTROL_VIEWS[group]
  }
  const [clickTogglePending, setClickTogglePending] = useState(false)
  const [clickToggleError, setClickToggleError] = useState(false)
  const [guideTogglePending, setGuideTogglePending] = useState(false)
  const [guideToggleError, setGuideToggleError] = useState(false)
  const [trackTogglePending, setTrackTogglePending] = useState(false)
  const [trackToggleError, setTrackToggleError] = useState(false)
  const [padTogglePending, setPadTogglePending] = useState(false)
  const [padToggleError, setPadToggleError] = useState(false)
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

  if (audioPanelOpen && !trackControls?.available && audioControlView === 'track-volume') {
    setAudioPanelOpen(false)
  }

  const guideTrackLinkActive = guideTrackLinked &&
    Boolean(trackControls?.available && trackControls.ready)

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

  useEffect(() => {
    if (!audioPanelOpen) return

    function dismissOnEscape(event: KeyboardEvent) {
      const panel = audioPanelRef.current
      if (event.key !== 'Escape' || !panel || panel.closest('[inert]')) return
      event.preventDefault()
      event.stopPropagation()
      setAudioPanelOpen(false)
    }

    document.addEventListener('keydown', dismissOnEscape)
    return () => document.removeEventListener('keydown', dismissOnEscape)
  }, [audioPanelOpen])

  const jumpToSamplerSection = useCallback(async (sectionIndex: number) => {
    if (nativeAudio) {
      await invoke('audio_sample_jump_to_section', { sectionIndex })
    } else {
      jumpBrowserSamplerToSection(sectionIndex)
    }
  }, [nativeAudio])

  useEffect(() => {
    let active = true
    let unlistenNative: (() => void) | null = null
    const updateSnapshot = (snapshot: BrowserPlaybackSnapshot) => {
      setSamplerPlayback(snapshot)
      setQueuedSection((current) => {
        if (!current) return null
        if (current.songId !== song.id) return null
        if (!snapshot.track && !snapshot.guide) return null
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
    const updateSectionIndex = (sectionIndex: number | null) => {
      if (!active) return
      setSamplerPlayback((current) => ({ ...current, trackSectionIndex: sectionIndex }))
    }
    const unsubscribeBrowser = nativeAudio
      ? null
      : subscribeBrowserSamplerSections(updateSectionIndex)
    if (nativeAudio) {
      void listen<number | null>('audio-sampler-section-changed', (event) => {
        updateSectionIndex(event.payload)
      }).then((unlisten) => {
        if (active) unlistenNative = unlisten
        else unlisten()
      }).catch(() => {})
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
      unsubscribeBrowser?.()
      unlistenNative?.()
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

  const clickToggleLabel = t(
    samplerPlayback.click ? 'player.samples.clickStop' : 'player.samples.clickStart',
  )
  const clickGestureHint = t('player.samples.clickGestureHint')
  const guideToggleLabel = t(
    samplerPlayback.guide ? 'player.samples.guideStop' : 'player.samples.guideStart',
  )
  const guideGestureHint = `${t('player.samples.guideGestureHint')} ${t(
    guideTrackLinked ? 'player.samples.guideTrackLinked' : 'player.samples.guideTrackUnlinked',
  )}`
  const trackToggleLabel = t(
    trackControls?.playing ? 'player.samples.trackStop' : 'player.samples.trackStart',
  )
  const trackGestureHint = `${t('player.samples.trackGestureHint')} ${t(
    guideTrackLinked ? 'player.samples.guideTrackLinked' : 'player.samples.guideTrackUnlinked',
  )}`
  const padToggleLabel = t(
    samplerPlayback.pad ? 'player.samples.padStop' : 'player.samples.padStart',
  )
  const padGestureHint = t('player.samples.padGestureHint')
  const activeTrackSectionIndex = samplerPlayback.track
    ? samplerPlayback.trackSectionIndex ?? null
    : null
  const activePlaybackSectionIndex = samplerPlayback.track || samplerPlayback.guide
    ? samplerPlayback.trackSectionIndex ?? null
    : null
  const activeSectionIndex = activePlaybackSectionIndex == null
    ? -1
    : sectionJumpTargetsForRender.findIndex(
        (target) => target?.sectionIndices.includes(activePlaybackSectionIndex),
      )
  const activeSectionTarget = activeSectionIndex >= 0
    ? sectionJumpTargetsForRender[activeSectionIndex]
    : null

  function openAudioControlCarousel(group: AudioControlGroup, direction: AudioPanelDirection) {
    const views = controlViewsForGroup(group)
    const initialIndex = direction === 'down' ? 0 : views.length - 2
    setAudioControlGroup(group)
    setAudioControlView(views[initialIndex])
    setAudioPanelDirection(direction)
    setAudioPanelOpen(true)
  }

  function cycleAudioControlCarousel(deltaY: number) {
    const views = controlViewsForGroup(audioControlGroup)
    const currentIndex = views.indexOf(audioControlView)
    const step = deltaY < 0 ? -1 : 1
    const nextIndex = (currentIndex + step + views.length) % views.length
    const nextView = views[nextIndex]
    setAudioControlView(nextView)
    setAudioPanelDirection(step < 0 ? 'up' : 'down')
    setAudioPanelOpen(nextView !== 'root')
  }

  const toggleClick = async () => {
    setClickToggleError(false)
    setClickTogglePending(true)
    try {
      if (!nativeAudio) {
        await prepareBrowserSampler()
      }
      const snapshot = nativeAudio
        ? await invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', { channel: 'click' })
        : await toggleBrowserSampler('click')
      setSamplerPlayback(snapshot)
    } catch {
      setClickToggleError(true)
    } finally {
      setClickTogglePending(false)
    }
  }

  const toggleGuide = async () => {
    setGuideToggleError(false)
    setGuideTogglePending(true)
    try {
      const startingGuide = !samplerPlayback.guide
      const sectionTimeline = Boolean(
        trackControls?.outlineReady &&
        trackControls.hasSections,
      )
      const channel = startingGuide && sectionTimeline
        ? 'guide_section'
        : 'guide'
      if (!nativeAudio) await prepareBrowserSampler()
      const snapshot = nativeAudio
        ? await invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', { channel })
        : await toggleBrowserSampler(channel)
      setSamplerPlayback(snapshot)
    } catch {
      setGuideToggleError(true)
    } finally {
      setGuideTogglePending(false)
    }
  }

  const toggleTrack = async () => {
    if (!trackControls?.available || !trackControls.ready) return
    setTrackToggleError(false)
    setTrackTogglePending(true)
    try {
      if (!await trackControls.togglePlayback()) {
        setTrackToggleError(true)
        return
      }
      const snapshot = nativeAudio
        ? await invoke<BrowserPlaybackSnapshot>('audio_sample_state')
        : getBrowserSamplerPlayback()
      setSamplerPlayback(snapshot)
    } catch {
      setTrackToggleError(true)
    } finally {
      setTrackTogglePending(false)
    }
  }

  const toggleLinkedPlayback = async (triggerChannel: VolumeToggleChannel) => {
    const controls = trackControls
    if (!guideTrackLinkActive || !controls?.available || !controls.ready || linkedPlaybackPending) return

    let guidePlaying = samplerPlayback.guide
    let trackPlaying = controls.playing
    const guideWasPlaying = guidePlaying
    const trackWasPlaying = trackPlaying
    const shouldPlay = !(triggerChannel === 'guide' ? guidePlaying : trackPlaying)
    setLinkedPlaybackPending(true)
    setGuideToggleError(false)
    setTrackToggleError(false)

    if (!nativeAudio) {
      try {
        if (!await controls.togglePlayback(true, true)) setTrackToggleError(true)
        const snapshot = getBrowserSamplerPlayback()
        setSamplerPlayback(snapshot)
        if (!snapshot.track) {
          setQueuedSection(null)
          setLoopedSectionState(null)
        }
      } finally {
        setLinkedPlaybackPending(false)
      }
      return
    }

    const setGuidePlaying = async (playing: boolean): Promise<boolean> => {
      if (guidePlaying === playing) return true
      try {
        const sectionTimeline = controls.outlineReady && controls.hasSections
        const channel = playing && sectionTimeline ? 'guide_section' : 'guide'
        const snapshot = await invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', { channel })
        setSamplerPlayback(snapshot)
        guidePlaying = snapshot.guide
        if (guidePlaying !== playing) setGuideToggleError(true)
        return guidePlaying === playing
      } catch {
        setGuideToggleError(true)
        return false
      }
    }

    const setTrackPlaying = async (playing: boolean): Promise<boolean> => {
      if (trackPlaying === playing) return true
      if (!await controls.togglePlayback()) {
        setTrackToggleError(true)
        return false
      }
      trackPlaying = playing
      try {
        const snapshot = await invoke<BrowserPlaybackSnapshot>('audio_sample_state')
        setSamplerPlayback(snapshot)
        trackPlaying = snapshot.track
      } catch {
        setSamplerPlayback((current) => ({ ...current, track: playing }))
      }
      if (trackPlaying !== playing) setTrackToggleError(true)
      return trackPlaying === playing
    }

    try {
      if (shouldPlay) {
        // Start the track first so the guide follows its section timeline.
        if (!await setTrackPlaying(true)) return
        if (!await setGuidePlaying(true)) {
          if (!trackWasPlaying) await setTrackPlaying(false)
          return
        }
      } else {
        if (!await setGuidePlaying(false)) return
        if (!await setTrackPlaying(false)) {
          if (guideWasPlaying) await setGuidePlaying(true)
        }
      }
    } finally {
      setLinkedPlaybackPending(false)
    }
  }

  const changeClickMode = (mode: ClickMode) => {
    updateSampleSettings({ ...sampleSettings, clickMode: mode })
    if (nativeAudio) {
      void invoke('audio_sample_set_click_mode', { mode }).catch(() => setClickToggleError(true))
    } else {
      setBrowserSamplerClickMode(mode)
    }
    setAudioPanelOpen(false)
  }

  const changeClickVolume = (volume: number) => {
    const nextMix = { ...mix, click: volume }
    setMix(nextMix)
    if (nativeAudio) {
      void invoke('audio_sample_set_mix', { mix: nextMix }).catch(() => setClickToggleError(true))
    } else {
      setBrowserSamplerMix(nextMix)
    }
  }

  const togglePad = async () => {
    setPadToggleError(false)
    setPadTogglePending(true)
    try {
      if (!nativeAudio) await prepareBrowserSampler()
      const snapshot = nativeAudio
        ? await invoke<BrowserPlaybackSnapshot>('audio_sample_toggle', { channel: 'pad' })
        : await toggleBrowserSampler('pad')
      setSamplerPlayback(snapshot)
    } catch {
      setPadToggleError(true)
    } finally {
      setPadTogglePending(false)
    }
  }

  const changePadSound = async (pad: (typeof PAD_PRESET_IDS)[number]) => {
    setAudioControlView('root')
    setAudioPanelOpen(false)
    if (pad === sampleSettings.pad) return

    updateSampleSettings({ ...sampleSettings, pad })
    setPadToggleError(false)
    try {
      const index = padPresetIndex(pad)
      if (nativeAudio) {
        await invoke('audio_sample_set_pad', { index })
      } else {
        await prepareBrowserSampler()
        await setBrowserSamplerPad(index)
      }
    } catch {
      setPadToggleError(true)
    }
  }

  const changePadVolume = (volume: number) => {
    const nextMix = { ...mix, pad: volume }
    setMix(nextMix)
    if (nativeAudio) {
      void invoke('audio_sample_set_mix', { mix: nextMix }).catch(() => setPadToggleError(true))
    } else {
      setBrowserSamplerMix(nextMix)
    }
  }

  const changeChannelVolume = (channel: VolumeToggleChannel, volume: number) => {
    const nextMix = { ...mix, [channel]: volume }
    setMix(nextMix)
    if (nativeAudio) {
      void invoke('audio_sample_set_mix', { mix: nextMix }).catch(() => {
        if (channel === 'guide') setGuideToggleError(true)
        else setTrackToggleError(true)
      })
    } else {
      setBrowserSamplerMix(nextMix)
    }
  }

  const channelVolumePanel = (channel: VolumeToggleChannel) => {
    const label = t('player.audio.volume')
    return (
      <div className="player-chords-three-column__setting-panel">
        <label
          className={cn(
            'player-chords-three-column__click-volume-label',
            'player-chords-three-column__click-volume-label--carousel-block',
          )}
        >
          <span>{label}</span>
          <input
            aria-label={label}
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={mix[channel]}
            onChange={(event) => changeChannelVolume(channel, Number(event.currentTarget.value))}
            className="player-chords-three-column__click-volume-slider"
            style={{ '--click-volume-progress': `${mix[channel] * 100}%` } as CSSProperties}
          />
          <span className="player-chords-three-column__click-volume-value">
            {Math.round(mix[channel] * 100)}%
          </span>
        </label>
      </div>
    )
  }

  const changePadBrightness = (brightness: number) => {
    updateSampleSettings({ ...sampleSettings, brightness })
    if (nativeAudio) {
      void invoke('audio_sample_set_pad_brightness', { brightness })
        .catch(() => setPadToggleError(true))
    } else {
      setBrowserSamplerPadBrightness(brightness)
    }
  }

  const changePadEnvelope = (envelope: 'attack' | 'release', milliseconds: number) => {
    updateSampleSettings({ ...sampleSettings, [envelope]: milliseconds })
    if (nativeAudio) {
      void invoke(`audio_sample_set_pad_${envelope}`, { milliseconds })
        .catch(() => setPadToggleError(true))
    } else if (envelope === 'attack') {
      setBrowserSamplerPadAttack(milliseconds)
    } else {
      setBrowserSamplerPadRelease(milliseconds)
    }
  }

  function setGuideTrackLinkedFromControl(linked: boolean) {
    if (linked) {
      if (trackControls?.available && trackControls.ready) setGuideTrackLinked(true)
      return
    }

    if (!nativeAudio && guideTrackLinkActive && samplerPlayback.track && samplerPlayback.guide) {
      void toggleLinkedPlayback('track')
    }
    setGuideTrackLinked(false)
  }

  const carouselGestures = useAudioCarouselGestures((target, dy) => {
    if (audioPanelOpen) {
      cycleAudioControlCarousel(dy)
      return
    }
    const group = target.closest('button')?.dataset.audioGroup
    if (group === 'click' || group === 'pad' || group === 'guide' || group === 'track') {
      openAudioControlCarousel(group, dy < 0 ? 'up' : 'down')
    }
  })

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
  const capoResetLabel = t('player.capo.reset')
  const [capoResetFirstWord, ...capoResetRemainingWords] = capoResetLabel.split(/\s+/)
  const meta = useMemo(
    () =>
      songMetaLines(
        songData,
        displayKey,
        soundingKey,
        selectedKey,
        capoFret,
        transposeOffset,
        metaLabels,
        tempoBpm,
      ),
    [songData, displayKey, soundingKey, selectedKey, capoFret, transposeOffset, metaLabels, tempoBpm],
  )
  const songTempo = typeof songData.tempo === 'number' && Number.isFinite(songData.tempo)
    ? songData.tempo
    : undefined
  const songDefaultTempo = songTempo == null ? null : Math.round(songTempo)
  const currentTempo = tempoBpm ?? songTempo ?? 120
  const tempoSliderValue = Math.max(20, Math.min(200, Math.round(currentTempo)))
  const { enter: audioPanelEnterOffset, exit: audioPanelExitOffset } =
    audioPanelOffsets(audioPanelDirection)
  const audioControlPages = controlViewsForGroup(audioControlGroup).filter(
    (view): view is AudioControlPageView => view !== 'root',
  )
  const audioControlPageIndex = audioControlView === 'root'
    ? -1
    : audioControlPages.indexOf(audioControlView)
  const audioPanelTransition = reduceMotion
    ? { duration: 0 }
    : { duration: 0.18, ease: 'easeOut' as const }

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
      data-player-audio-panel-open={audioPanelOpen || undefined}
      onClickCapture={(event) => {
        const keyTrigger = event.target instanceof Element &&
          event.target.closest('.player-chords-three-column__key-trigger')
        const tempoTrigger = event.target instanceof Element &&
          event.target.closest('.player-chords-three-column__tempo-trigger')
        if (
          !audioPanelOpen ||
          (event.target instanceof Element && event.target.closest('.player-chords-three-column__audio-carousel'))
        ) {
          return
        }
        event.stopPropagation()
        if (keyTrigger && keyChooser) {
          if (audioControlGroup === 'key') {
            setAudioPanelOpen(false)
          } else {
            openAudioControlCarousel('key', 'down')
          }
          return
        }
        if (tempoTrigger) {
          if (audioControlGroup === 'tempo') {
            setAudioPanelOpen(false)
          } else {
            openAudioControlCarousel('tempo', 'down')
          }
          return
        }
        setAudioPanelOpen(false)
      }}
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
      {clickToggleError || guideToggleError ? (
        <span role="alert" className="sr-only">{t('player.samples.failed')}</span>
      ) : null}
      {trackToggleError ? (
        <span role="alert" className="sr-only">{t('player.track.failed')}</span>
      ) : null}
      {padToggleError ? (
        <span role="alert" className="sr-only">{t('player.samples.failed')}</span>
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
            <div className="player-chords-three-column__heading min-w-0">
              <h1 className="player-chords-three-column__title">{title}</h1>
              {subtitle ? <p className="player-chords-three-column__subtitle">{subtitle}</p> : null}
            </div>
            <div
              className="player-chords-three-column__audio-carousel"
              {...carouselGestures}
            >
              <motion.div
                className="player-chords-three-column__audio-carousel-page"
                initial={false}
                animate={audioPanelOpen ? audioPanelExitOffset : { x: 0, y: 0 }}
                transition={audioPanelTransition}
                aria-hidden={audioPanelOpen}
                inert={audioPanelOpen}
              >
                <div
                  className="player-chords-three-column__control-toggles"
                >
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className={cn(
                    'player-chords-three-column__click-toggle [&_svg]:size-8',
                    samplerPlayback.click && 'player-chords-three-column__click-toggle--active',
                  )}
                  aria-label={clickToggleLabel}
                  aria-description={clickGestureHint}
                  title={`${clickToggleLabel} · ${clickGestureHint}`}
                  aria-pressed={samplerPlayback.click}
                  disabled={clickTogglePending}
                  data-audio-group="click"
                  onClick={() => {
                    void toggleClick()
                  }}
                >
                  <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
                    <path d="M9 3h6l4 18H5L9 3Z" />
                    <path d="M12 6v8" />
                    <path d="m12 14 4-5" />
                  </svg>
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className={cn(
                    'player-chords-three-column__click-toggle player-chords-three-column__pad-toggle [&_svg]:size-8',
                    samplerPlayback.pad && 'player-chords-three-column__click-toggle--active',
                  )}
                  aria-label={padToggleLabel}
                  aria-description={padGestureHint}
                  title={`${padToggleLabel} · ${padGestureHint}`}
                  aria-pressed={samplerPlayback.pad}
                  disabled={padTogglePending}
                  data-audio-group="pad"
                  onClick={() => {
                    void togglePad()
                  }}
                >
                  <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
                    <path d="M2 6c.6.5 1.2 1 2.5 1 2.5 0 2.5-2 5-2s2.5 2 5 2 2.5-2 5-2c1.3 0 1.9.5 2.5 1" />
                    <path d="M2 12c.6.5 1.2 1 2.5 1 2.5 0 2.5-2 5-2s2.5 2 5 2 2.5-2 5-2c1.3 0 1.9.5 2.5 1" />
                    <path d="M2 18c.6.5 1.2 1 2.5 1 2.5 0 2.5-2 5-2s2.5 2 5 2 2.5-2 5-2c1.3 0 1.9.5 2.5 1" />
                  </svg>
                </Button>
                <div className="player-chords-three-column__linked-controls">
                  <Button
                    type="button"
                    variant="outline"
                    size="icon"
                    className={cn(
                      'player-chords-three-column__click-toggle [&_svg]:size-8',
                      samplerPlayback.guide && 'player-chords-three-column__click-toggle--active',
                    )}
                    aria-label={guideToggleLabel}
                    aria-description={guideGestureHint}
                    title={`${guideToggleLabel} · ${guideGestureHint}`}
                    aria-pressed={samplerPlayback.guide}
                    disabled={
                      guideTogglePending ||
                      trackTogglePending ||
                      linkedPlaybackPending ||
                      (guideTrackLinked && trackControls?.available
                        ? !trackControls?.ready
                        : Boolean(
                            (trackControls?.playing ?? samplerPlayback.track) &&
                            !samplerPlayback.guide,
                          ))
                    }
                    data-audio-group="guide"
                    onClick={() => {
                      void (guideTrackLinkActive
                        ? toggleLinkedPlayback('guide')
                        : toggleGuide())
                    }}
                  >
                    <span className="text-[0.7rem] font-semibold tracking-widest" aria-hidden="true">1 2 3 4</span>
                  </Button>
                  {trackControls?.available ? (
                    <>
                      {guideTrackLinked ? (
                        <span
                          className="player-chords-three-column__link-indicator"
                          aria-hidden="true"
                        >
                          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                            <path d="M10 13a5 5 0 0 0 7.07 0l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" />
                            <path d="M14 11a5 5 0 0 0-7.07 0l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" />
                          </svg>
                        </span>
                      ) : null}
                      <Button
                        type="button"
                        variant="outline"
                        size="icon"
                        className={cn(
                          'player-chords-three-column__click-toggle [&_svg]:size-8',
                          trackControls.playing && 'player-chords-three-column__click-toggle--active',
                        )}
                        aria-label={trackToggleLabel}
                        aria-description={trackGestureHint}
                        title={`${trackToggleLabel} · ${trackGestureHint}`}
                        aria-pressed={trackControls.playing}
                        disabled={
                          !trackControls.ready ||
                          trackTogglePending ||
                          guideTogglePending ||
                          linkedPlaybackPending ||
                          (!guideTrackLinkActive &&
                            samplerPlayback.guide &&
                            !(trackControls.playing ?? samplerPlayback.track))
                        }
                        data-audio-group="track"
                        onClick={() => {
                          void (guideTrackLinkActive
                            ? toggleLinkedPlayback('track')
                            : toggleTrack())
                        }}
                      >
                        <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
                          <path d="M9 18V5l12-2v13" />
                          <circle cx="6" cy="18" r="3" />
                          <circle cx="18" cy="16" r="3" />
                        </svg>
                      </Button>
                    </>
                  ) : null}
                </div>
                </div>
              </motion.div>
              <motion.div
                key={audioControlView}
                className="player-chords-three-column__audio-carousel-page"
                initial={audioPanelEnterOffset}
                animate={audioPanelOpen ? { x: 0, y: 0 } : audioPanelEnterOffset}
                transition={audioPanelTransition}
                aria-hidden={!audioPanelOpen}
                inert={!audioPanelOpen}
              >
              <div
                ref={audioPanelRef}
                className="player-chords-three-column__control-panel"
                role="group"
                aria-label={t(
                  audioControlGroup === 'key'
                    ? 'player.key.title'
                    : audioControlGroup === 'tempo'
                      ? 'player.tempo.title'
                      : 'player.audio.title',
                )}
              >
                {audioControlGroup === 'key' ? (
                  <>
                    {audioControlView === 'key-selection' ? (
                      <div
                        className="player-chords-three-column__key-options"
                        role="group"
                        aria-label={t('player.key.title')}
                      >
                        {MUSICAL_KEYS.map((key) => (
                          <Button
                            key={key}
                            ref={selectedKey === key ? centerSelectedKeyOption : undefined}
                            type="button"
                            size="sm"
                            variant={selectedKey === key ? 'default' : 'outline'}
                            className={cn(
                              'player-chords-three-column__click-toggle',
                              'player-chords-three-column__key-option',
                              selectedKey === key && 'player-chords-three-column__click-toggle--active',
                            )}
                            data-testid={`key-option-${key}`}
                            onClick={() => {
                              if (key === keyChooser?.baseKey && (transposeOffset ?? 0) === 0) {
                                keyChooser?.onSelectKey(null)
                                return
                              }
                              keyChooser?.onSelectKey(key)
                            }}
                          >
                            <span className="player-chords-three-column__key-option-label">
                              <span>{key}</span>
                              {key === keyChooser?.baseKey ? (
                                <span className="player-chords-three-column__key-option-default">
                                  {t('player.transpose.default')}
                                </span>
                              ) : null}
                            </span>
                          </Button>
                        ))}
                      </div>
                    ) : null}
                    {audioControlView === 'capo-selection' ? (
                      <div
                        className="player-chords-three-column__key-options"
                        role="group"
                        aria-label={t('player.capo.title')}
                      >
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          className="player-chords-three-column__click-toggle player-chords-three-column__capo-reset"
                          aria-label={capoResetLabel}
                          disabled={!keyChooser?.canResetCapo}
                          onClick={() => keyChooser?.onResetCapo()}
                        >
                          <span>
                            {capoResetFirstWord}
                            <br />
                            {capoResetRemainingWords.join(' ')}
                          </span>
                        </Button>
                        {keyChooser?.capoShapeOptions.map(({ key, fret }) => (
                          <Button
                            key={key}
                            type="button"
                            size="sm"
                            variant={keyChooser.capoShapeKey === key ? 'default' : 'outline'}
                            className={cn(
                              'player-chords-three-column__click-toggle',
                              keyChooser.capoShapeKey === key &&
                                'player-chords-three-column__click-toggle--active',
                            )}
                            aria-label={t('player.capo.playIn', { key, fret })}
                            data-testid={`capo-shape-${key}`}
                            onClick={() => keyChooser.onSelectCapoShape(key)}
                          >
                            {t('player.capo.shape', { key, fret })}
                          </Button>
                        ))}
                      </div>
                    ) : null}
                    {audioControlView === 'transpose-selection' ? (
                      <div
                        className="player-chords-three-column__key-options"
                        role="group"
                        aria-label={t('player.transpose.title')}
                      >
                        {keyChooser?.transposeOptions.map(({ offset, key }) => (
                          <Button
                            key={offset}
                            type="button"
                            size="sm"
                            variant={transposeOffset === offset ? 'default' : 'outline'}
                            className={cn(
                              'player-chords-three-column__click-toggle',
                              transposeOffset === offset &&
                                'player-chords-three-column__click-toggle--active',
                            )}
                            data-testid={`transpose-offset-${offset}`}
                            onClick={() => keyChooser.onSelectTransposeOffset(offset)}
                          >
                            {offset === 0
                              ? t('player.transpose.default')
                              : `${key} (${formatPlayedKeyOffset(offset)})`}
                          </Button>
                        ))}
                      </div>
                    ) : null}
                  </>
                ) : (
                  <>
                {audioControlView === 'click-modes' ? (
                  <div
                    className="player-chords-three-column__click-submenu"
                    role="group"
                    aria-label={`${t('player.audio.click')} ${t('player.audio.clickMode')}`}
                  >
                    {(['soft', 'hard', 'weighted'] as const).map((mode) => (
                      <Button
                        key={mode}
                        ref={sampleSettings.clickMode === mode ? revealSelectedAudioOption : undefined}
                        type="button"
                        size="sm"
                        variant="outline"
                        className={cn(
                          'player-chords-three-column__click-toggle',
                          sampleSettings.clickMode === mode &&
                            'player-chords-three-column__click-toggle--active',
                        )}
                        aria-pressed={sampleSettings.clickMode === mode}
                        onClick={() => changeClickMode(mode)}
                      >
                        {t(`player.audio.clickModes.${mode}`)}
                      </Button>
                    ))}
                  </div>
                ) : null}
                {audioControlView === 'click-volume' ? (
                  <div className="player-chords-three-column__setting-panel">
                    <label
                      className={cn(
                        'player-chords-three-column__click-volume-label',
                        'player-chords-three-column__click-volume-label--carousel-block',
                      )}
                    >
                      <span>{t('player.audio.volume')}</span>
                      <input
                        aria-label={`${t('player.audio.click')} ${t('player.audio.volume')}`}
                        type="range"
                        min={0}
                        max={1}
                        step={0.05}
                        value={mix.click}
                        onChange={(event) => changeClickVolume(Number(event.currentTarget.value))}
                        className="player-chords-three-column__click-volume-slider"
                        style={{ '--click-volume-progress': `${mix.click * 100}%` } as CSSProperties}
                      />
                      <span className="player-chords-three-column__click-volume-value">
                        {Math.round(mix.click * 100)}%
                      </span>
                    </label>
                  </div>
                ) : null}
                {audioControlView === 'pad-sounds' ? (
                  <div className="player-chords-three-column__pad-sounds" role="group" aria-label={t('player.audio.padSound')}>
                    {PAD_PRESET_IDS.map((pad) => (
                      <Button
                        key={pad}
                        ref={sampleSettings.pad === pad ? revealSelectedAudioOption : undefined}
                        type="button"
                        size="sm"
                        variant="outline"
                        className={cn(
                          'player-chords-three-column__click-toggle',
                          sampleSettings.pad === pad &&
                            'player-chords-three-column__click-toggle--active',
                        )}
                        aria-pressed={sampleSettings.pad === pad}
                        onClick={() => void changePadSound(pad)}
                      >
                        {t(`player.audio.padOptions.${pad}`)}
                      </Button>
                    ))}
                  </div>
                ) : null}
                {audioControlView === 'pad-volume' ? (
                  <div className="player-chords-three-column__setting-panel">
                    <label
                      className={cn(
                        'player-chords-three-column__click-volume-label',
                        'player-chords-three-column__click-volume-label--carousel-block',
                      )}
                    >
                      <span>{t('player.audio.volume')}</span>
                      <input
                        aria-label={`${t('player.audio.pad')} ${t('player.audio.volume')}`}
                        type="range"
                        min={0}
                        max={1}
                        step={0.05}
                        value={mix.pad}
                        onChange={(event) => changePadVolume(Number(event.currentTarget.value))}
                        className="player-chords-three-column__click-volume-slider"
                        style={{ '--click-volume-progress': `${mix.pad * 100}%` } as CSSProperties}
                      />
                      <span className="player-chords-three-column__click-volume-value">
                        {Math.round(mix.pad * 100)}%
                      </span>
                    </label>
                  </div>
                ) : null}
                {audioControlView === 'guide-volume' ? channelVolumePanel('guide') : null}
                {audioControlView === 'track-volume' ? channelVolumePanel('track') : null}
                {audioControlView === 'guide-track-link' ? (
                  <div className="player-chords-three-column__setting-panel">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      className={cn(
                        'player-chords-three-column__click-toggle',
                        guideTrackLinked && 'player-chords-three-column__click-toggle--active',
                      )}
                      aria-label={t(
                        guideTrackLinked
                          ? 'player.audio.unlinkGuideTrack'
                          : 'player.audio.linkGuideTrack',
                      )}
                      aria-pressed={guideTrackLinked}
                      disabled={
                        !guideTrackLinked && !(trackControls?.available && trackControls.ready)
                      }
                      onClick={() => setGuideTrackLinkedFromControl(!guideTrackLinked)}
                    >
                      {t(
                        guideTrackLinked
                          ? 'player.audio.unlinkGuideTrack'
                          : 'player.audio.linkGuideTrack',
                      )}
                    </Button>
                  </div>
                ) : null}
                {audioControlView === 'pad-brightness' ? (
                  <div className="player-chords-three-column__setting-panel">
                    <label
                      className={cn(
                        'player-chords-three-column__click-volume-label',
                        'player-chords-three-column__click-volume-label--carousel-block',
                      )}
                    >
                      <span>{t('player.audio.brightness')}</span>
                      <input
                        aria-label={t('player.audio.brightness')}
                        type="range"
                        min={0}
                        max={1}
                        step={0.05}
                        value={sampleSettings.brightness}
                        onChange={(event) => changePadBrightness(Number(event.currentTarget.value))}
                        className="player-chords-three-column__click-volume-slider"
                        style={{ '--click-volume-progress': `${sampleSettings.brightness * 100}%` } as CSSProperties}
                      />
                      <span className="player-chords-three-column__click-volume-value">
                        {Math.round(sampleSettings.brightness * 100)}%
                      </span>
                    </label>
                  </div>
                ) : null}
                {audioControlView === 'pad-envelope' ? (
                  <div className="player-chords-three-column__pad-envelope">
                    {(['attack', 'release'] as const).map((envelope) => (
                      <label key={envelope} className="player-chords-three-column__click-volume-label">
                        <span>{t(`player.audio.${envelope}`)}</span>
                        <input
                          aria-label={t(`player.audio.${envelope}`)}
                          type="range"
                          min={0}
                          max={10000}
                          step={1}
                          value={sampleSettings[envelope]}
                          onChange={(event) => changePadEnvelope(envelope, Number(event.currentTarget.value))}
                          className="player-chords-three-column__click-volume-slider"
                          style={{
                            '--click-volume-progress': `${(sampleSettings[envelope] / 10000) * 100}%`,
                          } as CSSProperties}
                        />
                        <span className="player-chords-three-column__click-volume-value">
                          {(sampleSettings[envelope] / 1000).toFixed(1)}s
                        </span>
                      </label>
                    ))}
                  </div>
                ) : null}
                {audioControlView === 'tempo-bpm' ? (
                  <div className="player-chords-three-column__setting-panel">
                    <label
                      className={cn(
                        'player-chords-three-column__click-volume-label',
                        'player-chords-three-column__click-volume-label--carousel-block',
                      )}
                    >
                      <span>
                        {songDefaultTempo == null
                          ? t('player.tempo.inputLabel')
                          : (
                            <span className="player-chords-three-column__tempo-default">
                              <span>{t('player.tempo.defaultLabel')}</span>
                              <span className="player-chords-three-column__tempo-default-value">
                                {songDefaultTempo} BPM
                              </span>
                            </span>
                          )}
                      </span>
                      <input
                        aria-label={t('player.tempo.current', { bpm: tempoSliderValue })}
                        aria-description={songDefaultTempo == null
                          ? undefined
                          : t('player.tempo.songDefault', { bpm: songDefaultTempo })}
                        type="range"
                        min={20}
                        max={200}
                        step={1}
                        value={tempoSliderValue}
                        onChange={(event) => onTempoChange?.(Number(event.currentTarget.value))}
                        className="player-chords-three-column__click-volume-slider"
                        style={{
                          '--click-volume-progress': `${((tempoSliderValue - 20) / 180) * 100}%`,
                        } as CSSProperties}
                      />
                      <span className="player-chords-three-column__click-volume-value">
                        {tempoSliderValue} BPM
                      </span>
                    </label>
                  </div>
                ) : null}
                  </>
                )}
                </div>
              </motion.div>
              {/* Keep the indicators fixed while the carousel page content slides. */}
              {audioPanelOpen && audioControlPageIndex >= 0 ? (
                <ol className="player-chords-three-column__page-indicators">
                  <li>
                    <button
                      type="button"
                      className={cn(
                        'player-chords-three-column__page-indicator',
                        'player-chords-three-column__page-indicator--menu',
                      )}
                      aria-label={t('player.audio.mainMenu')}
                      onClick={() => {
                        setAudioPanelDirection('up')
                        setAudioControlView('root')
                        setAudioPanelOpen(false)
                      }}
                    />
                  </li>
                  {audioControlPages.map((view, index) => (
                    <li key={view}>
                      <button
                        type="button"
                        className={cn(
                          'player-chords-three-column__page-indicator',
                          index === audioControlPageIndex &&
                            'player-chords-three-column__page-indicator--active',
                        )}
                        aria-label={[
                          t('rooms.page', {
                            page: index + 1,
                            total: audioControlPages.length,
                          }),
                          audioControlGroup === 'key'
                            ? t(
                                view === 'key-selection'
                                  ? 'player.key.title'
                                  : view === 'capo-selection'
                                    ? 'player.capo.title'
                                    : 'player.transpose.title',
                              )
                            : audioControlGroup === 'tempo'
                              ? t('player.tempo.title')
                              : null,
                        ].filter(Boolean).join(', ')}
                        aria-current={index === audioControlPageIndex ? 'page' : undefined}
                        onClick={() => {
                          if (index === audioControlPageIndex) return
                          setAudioPanelDirection(index < audioControlPageIndex ? 'up' : 'down')
                          setAudioControlView(view)
                          setAudioPanelOpen(true)
                        }}
                      />
                    </li>
                  ))}
                  <li>
                    <button
                      type="button"
                      className={cn(
                        'player-chords-three-column__page-indicator',
                        'player-chords-three-column__page-indicator--menu',
                      )}
                      aria-label={t('player.audio.mainMenu')}
                      onClick={() => {
                        setAudioPanelDirection('down')
                        setAudioControlView('root')
                        setAudioPanelOpen(false)
                      }}
                    />
                  </li>
                </ol>
              ) : null}
            </div>
            {meta.keyLine || meta.tempoLine ? (
              <div className="player-chords-three-column__meta">
                {meta.keyLine ? (
                  keyChooser ? (
                    <button
                      type="button"
                      className="player-chords-three-column__meta-line player-chords-three-column__key-trigger"
                      aria-label={t('player.key.current', { key: selectedKey ?? t('player.transpose.default') })}
                      aria-expanded={audioPanelOpen && audioControlGroup === 'key'}
                      data-player-audio-panel-open
                      onClick={() => openAudioControlCarousel('key', 'down')}
                    >
                      {meta.keyLine}
                    </button>
                  ) : (
                    <p className="player-chords-three-column__meta-line">{meta.keyLine}</p>
                  )
                ) : null}
                {meta.tempoLine ? (
                  typeof (tempoBpm ?? songTempo) === 'number' ? (
                    <button
                      type="button"
                      className="player-chords-three-column__meta-line player-chords-three-column__tempo-trigger"
                      aria-label={t('player.tempo.current', { bpm: tempoBpm ?? songTempo })}
                      aria-expanded={audioPanelOpen && audioControlGroup === 'tempo'}
                      data-player-audio-panel-open
                      onClick={() => openAudioControlCarousel('tempo', 'down')}
                    >
                      {meta.tempoLine}
                    </button>
                  ) : (
                    <p className="player-chords-three-column__meta-line">{meta.tempoLine}</p>
                  )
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
                            activePlaybackSectionIndex ?? -1,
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
                            (samplerPlayback.track || samplerPlayback.guide) &&
                            sectionIndex === activeSectionIndex
                          const isPlayingContextSection =
                            (samplerPlayback.track || samplerPlayback.guide) &&
                            sectionIndex === previousContentSection
                          const isLoopingSection =
                            loopedSection?.songId === song.id &&
                            loopedSection.displayIndex === sectionIndex
                          return renderColumnSection(
                            section,
                            sectionIndex,
                            section?.preview || !(samplerPlayback.track || samplerPlayback.guide)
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
                            isPlayingSection && samplerPlayback.track && target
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
