type SinkContext = AudioContext & { setSinkId?: (id: string) => Promise<void> }
type OutputPicker = MediaDevices & { selectAudioOutput?: () => Promise<MediaDeviceInfo> }

export function supportsBrowserOutputs() {
  return typeof AudioContext !== 'undefined' && (
    typeof (AudioContext.prototype as SinkContext).setSinkId === 'function'
    || (typeof HTMLMediaElement !== 'undefined' && typeof HTMLMediaElement.prototype.setSinkId === 'function')
  )
}

export function browserOutputPicker() {
  const media: OutputPicker | undefined = navigator.mediaDevices
  return media?.selectAudioOutput?.bind(media)
}

export async function browserOutputs() {
  if (!supportsBrowserOutputs() || !navigator.mediaDevices?.enumerateDevices) return []
  const devices = await navigator.mediaDevices.enumerateDevices()
  return devices.filter(d => d.kind === 'audiooutput' && d.deviceId && d.deviceId !== 'default')
}

export async function sinkChannelCount(id: string) {
  const context: SinkContext = new AudioContext({ sampleRate: 48000 })
  try {
    if (context.setSinkId) {
      await context.setSinkId(id)
      return Math.min(32, context.destination.maxChannelCount || 2)
    }
    await new Audio().setSinkId(id)
    return 2
  } finally {
    await context.close()
  }
}
