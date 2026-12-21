import init, { decodeTrack } from '@worshipviewer/chordlib-wasm'

self.onmessage = async ({ data }: MessageEvent<ArrayBuffer>) => {
  try {
    await init()
    const pcm = decodeTrack(new Uint8Array(data))
    self.postMessage(pcm, { transfer: [pcm.buffer] })
  } catch (error) {
    self.postMessage(String(error))
  }
}
