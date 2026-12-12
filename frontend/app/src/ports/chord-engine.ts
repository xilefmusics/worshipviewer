/** Chord symbol spelling mode for format/render. */
export type ChordRepresentation = 'default' | 'nashville'

export type FormatChordProOptions = {
  key?: string
  representation?: ChordRepresentation
  /** Zero-based language index in the song. */
  language?: number
  /** When true, emit Worship Pro features (durations, `&` lines, etc.). */
  worshipPro?: boolean
}

export type FormatMarkdownOptions = {
  representation?: ChordRepresentation
}

export type FormatPresentationOptions = {
  key?: string
  representation?: ChordRepresentation
  /** Zero-based language index; used by ProPresenter export. */
  language?: number
}

export type RenderA4HtmlOptions = {
  key?: string
  representation?: ChordRepresentation
  language?: number
  /** Scale factor for DIN-A4 layout (player/editor viewport height / 1123). */
  scale?: number
  /** Capo fret applied by chordlib while rendering the page or sections. */
  capo?: number
}

/** Structured song payload (`Song.data` / chordlib wire JSON). */
export type ChordSongData = Record<string, unknown>

/** One entry in a song section flow (`chordlib::types::SongFlowItem`). */
export type SongFlowItem = {
  title: string
  occurrence_index: number
  repeats: number
}

/** One ordered song section with its duration in notated meter beats. */
export type SongOutlineItem = SongFlowItem & {
  beats: number
}

/**
 * Port for ChordPro parse/format and DIN-A4 HTML preview.
 * Web implementation loads `@worshipviewer/chordlib-wasm` lazily.
 */
export interface ChordEngine {
  parseChordPro(source: string): ChordSongData
  parseMarkdown(source: string): ChordSongData
  parsePdf(bytes: Uint8Array): ChordSongData
  parseSongBeamer(bytes: Uint8Array): ChordSongData
  parseProPresenter(bytes: Uint8Array): ChordSongData
  parseUltimateGuitarHtml(html: string): ChordSongData
  formatChordPro(song: ChordSongData, options?: FormatChordProOptions): string
  formatMarkdown(song: ChordSongData, options?: FormatMarkdownOptions): string
  formatSongBeamer(song: ChordSongData, options?: FormatPresentationOptions): Uint8Array
  formatProPresenter(song: ChordSongData, options?: FormatPresentationOptions): Uint8Array
  renderA4Html(song: ChordSongData, options?: RenderA4HtmlOptions): { html: string; css: string }
  renderA4SectionHtmls(
    song: ChordSongData,
    options?: RenderA4HtmlOptions,
  ): { sections: string[]; css: string }
  transpose(song: ChordSongData, key: string): ChordSongData
  /** Copy lyric bodies into empty repeat/reference sections (`Song::fill_section_references`). */
  fillSectionReferences(song: ChordSongData): ChordSongData
  /** Distinct section items in first-seen order (`Song::flow_items`). */
  flowItems(song: ChordSongData): SongFlowItem[]
  /** Default section flow including repeats (`Song::custom_flow`). */
  customFlow(song: ChordSongData): SongFlowItem[]
  /** Ordered section outline with chord-duration totals (`Song::outline`). */
  songOutline(song: ChordSongData): SongOutlineItem[]
  /** Reorder and repeat sections to match a custom flow (`Song::apply_flow`). */
  applyFlow(song: ChordSongData, flow: SongFlowItem[]): ChordSongData
}

export class ChordEngineError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'ChordEngineError'
  }
}
