import { invoke, isTauri } from '@tauri-apps/api/core'

import { readSampleOutputRoutes } from '@/lib/player/audio-sample-output-routes'

const PREPARE_COMMAND = 'audio_sample_prepare'
const unavailableCommands = new Set([
  `Command ${PREPARE_COMMAND} not found`,
  `Command ${PREPARE_COMMAND} not allowed by ACL`,
  `${PREPARE_COMMAND} not allowed. Command not found`,
])

let preparation: Promise<void> | null = null

export async function prepareNativeSampler(): Promise<void> {
  if (!isTauri()) return
  preparation ??= invoke<void>(PREPARE_COMMAND, { routes: readSampleOutputRoutes() })
    .catch((error: unknown) => {
      const message = error instanceof Error ? error.message : String(error)
      // The hosted app also runs inside desktop versions without this command.
      if (!unavailableCommands.has(message)) throw error
    })
    .finally(() => { preparation = null })
  return preparation
}
