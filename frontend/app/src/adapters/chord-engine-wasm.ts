import {
  ChordEngineError,
  type ChordEngine,
  type ChordSongData,
  type FormatChordProOptions,
  type FormatMarkdownOptions,
  type FormatPresentationOptions,
  type RenderA4HtmlOptions,
  type SongFlowItem,
  type SongOutlineItem,
} from '@/ports/chord-engine'

type WasmModule = typeof import('@worshipviewer/chordlib-wasm')

let wasmInit: Promise<WasmModule> | null = null

function loadWasmModule(): Promise<WasmModule> {
  wasmInit ??= (async () => {
    const mod = await import('@worshipviewer/chordlib-wasm')
    await mod.default()
    return mod
  })()
  return wasmInit
}

function parseSongJson(json: string): ChordSongData {
  return JSON.parse(json) as ChordSongData
}

function wrapWasmError<T>(fn: () => T): T {
  try {
    return fn()
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e)
    throw new ChordEngineError(message)
  }
}

/** Reset cached WASM init (tests). */
export function resetWasmChordEngineCache(): void {
  wasmInit = null
}

export async function createWasmChordEngine(): Promise<ChordEngine> {
  const wasm = await loadWasmModule()

  return {
    parseChordPro(source: string) {
      return wrapWasmError(() => parseSongJson(wasm.parseChordPro(source)))
    },

    parseMarkdown(source: string) {
      return wrapWasmError(() => parseSongJson(wasm.parseMarkdown(source)))
    },

    parsePdf(bytes: Uint8Array) {
      return wrapWasmError(() => parseSongJson(wasm.parsePdf(bytes)))
    },

    parseSongBeamer(bytes: Uint8Array) {
      return wrapWasmError(() => parseSongJson(wasm.parseSongBeamer(bytes)))
    },

    parseProPresenter(bytes: Uint8Array) {
      return wrapWasmError(() => parseSongJson(wasm.parseProPresenter(bytes)))
    },

    parseUltimateGuitarHtml(html: string) {
      return wrapWasmError(() => parseSongJson(wasm.parseUltimateGuitarHtml(html)))
    },

    formatChordPro(song: ChordSongData, options?: FormatChordProOptions) {
      const json = JSON.stringify(song)
      return wrapWasmError(() =>
        wasm.formatChordPro(
          json,
          options?.worshipPro ?? false,
          options?.key,
          options?.representation,
          options?.language,
        ),
      )
    },

    formatMarkdown(song: ChordSongData, options?: FormatMarkdownOptions) {
      const json = JSON.stringify(song)
      return wrapWasmError(() => wasm.formatMarkdown(json, options?.representation))
    },

    formatSongBeamer(song: ChordSongData, options?: FormatPresentationOptions) {
      const json = JSON.stringify(song)
      return wrapWasmError(() =>
        wasm.formatSongBeamer(json, options?.key, options?.representation),
      )
    },

    formatProPresenter(song: ChordSongData, options?: FormatPresentationOptions) {
      const json = JSON.stringify(song)
      return wrapWasmError(() =>
        wasm.formatProPresenter(
          json,
          options?.key,
          options?.representation,
          options?.language,
        ),
      )
    },

    renderA4Html(song: ChordSongData, options?: RenderA4HtmlOptions) {
      const json = JSON.stringify(song)
      const page = wrapWasmError(() =>
        wasm.renderA4Html(
          json,
          options?.key,
          options?.representation,
          options?.language,
          options?.scale,
          options?.capo,
        ),
      )
      return { html: page.html, css: page.css }
    },

    renderA4SectionHtmls(song: ChordSongData, options?: RenderA4HtmlOptions) {
      const json = JSON.stringify(song)
      const page = wrapWasmError(() =>
        wasm.renderA4SectionHtmls(
          json,
          options?.key,
          options?.representation,
          options?.language,
          options?.scale,
          options?.capo,
        ),
      )
      return { sections: page.sections, css: page.css }
    },

    transpose(song: ChordSongData, key: string) {
      const json = JSON.stringify(song)
      return wrapWasmError(() => parseSongJson(wasm.transposeSong(json, key)))
    },

    fillSectionReferences(song: ChordSongData) {
      const json = JSON.stringify(song)
      return wrapWasmError(() => parseSongJson(wasm.fillSectionReferences(json)))
    },

    flowItems(song: ChordSongData): SongFlowItem[] {
      const json = JSON.stringify(song)
      return wrapWasmError(() => JSON.parse(wasm.songFlowItems(json)) as SongFlowItem[])
    },

    customFlow(song: ChordSongData): SongFlowItem[] {
      const json = JSON.stringify(song)
      return wrapWasmError(() => JSON.parse(wasm.songCustomFlow(json)) as SongFlowItem[])
    },

    songOutline(song: ChordSongData): SongOutlineItem[] {
      const json = JSON.stringify(song)
      return wrapWasmError(() => JSON.parse(wasm.songOutline(json)) as SongOutlineItem[])
    },

    applyFlow(song: ChordSongData, flow: SongFlowItem[]) {
      const json = JSON.stringify(song)
      const flowJson = JSON.stringify(flow)
      return wrapWasmError(() => parseSongJson(wasm.applySongFlow(json, flowJson)))
    },
  }
}
