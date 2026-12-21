import type { TrackBuffer } from '@worshipviewer/chordlib-wasm'

async function decode(bytes: ArrayBuffer, signal: AbortSignal): Promise<Float32Array> {
  signal.throwIfAborted()
  const worker = new Worker(new URL('./song-track-decoder.worker.ts', import.meta.url), {
    type: 'module',
  })
  try {
    return await new Promise<Float32Array>((resolve, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), { once: true })
      worker.onerror = (event) => reject(new Error(event.message))
      worker.onmessageerror = () => reject(new Error('Invalid decoder response'))
      worker.onmessage = ({ data }: MessageEvent<Float32Array | string>) => {
        if (typeof data === 'string') reject(new Error(data))
        else resolve(data)
      }
      // Keep the compressed download cached across song changes.
      worker.postMessage(bytes)
    })
  } finally {
    worker.terminate()
  }
}

export async function prepareTrackAudio(
  bytes: ArrayBuffer,
  BufferType: typeof TrackBuffer,
  signal: AbortSignal,
) {
  const pcm = await decode(bytes, signal)
  signal.throwIfAborted()
  const buffer = new BufferType(pcm.length)
  // Yield between short copies so the Web Audio router can refill during playback.
  const chunk = 256 * 1024
  try {
    for (let offset = 0; offset < pcm.length; offset += chunk) {
      if (offset) await new Promise<void>((resolve) => setTimeout(resolve, 0))
      signal.throwIfAborted()
      buffer.append(pcm.subarray(offset, offset + chunk))
    }
  } catch (error) {
    buffer.free()
    throw error
  }
  return buffer.finish()
}
