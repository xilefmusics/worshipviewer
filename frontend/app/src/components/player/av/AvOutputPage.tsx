import { invoke, isTauri } from '@tauri-apps/api/core'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { AvProjectedRemoteLayer } from '@/components/player/av/AvProjectedRemoteLayer'
import { AvSlideView } from '@/components/player/av/AvSlideView'
import { DEFAULT_AV_PREFERENCES } from '@/lib/player/av-preferences'
import {
  isTimedProjectionContent,
  slideViewPropsFromCommand,
  type AvProjectionAckError,
  type AvProjectionCommand,
  type AvProjectionPlaybackAck,
} from '@/lib/player/av-projection-protocol'
import {
  AV_OUTPUT_HEARTBEAT_MS,
  applyOutputCommand,
  outputAckForApply,
  type AvOutputProjectionState,
} from '@/lib/player/av-projection-reducer'
import {
  createAvProjectionChannel,
  removeAvOutputPresence,
  readOrCreateAvOutputId,
  writeAvOutputPresence,
} from '@/lib/player/av-projection-sync'

import './player-av.css'

type AvOutputPageProps = {
  sessionId: string
  allowFullscreenOnDblClick?: boolean
}

function shouldDeferOutputAck(command: AvProjectionCommand | null): boolean {
  if (!command) return false
  if (command.content.type === 'deck_page' && command.screenState === 'live') return true
  return isTimedProjectionContent(command.content)
}

export function AvOutputPage({
  sessionId,
  allowFullscreenOnDblClick = true,
}: AvOutputPageProps) {
  const { t } = useTranslation()
  const [outputId] = useState(() => readOrCreateAvOutputId())
  const [state, setState] = useState<AvOutputProjectionState>({
    outputId,
    appliedCommandId: null,
    command: null,
  })
  const stateRef = useRef(state)
  const sendRef = useRef<((commandAck: ReturnType<typeof outputAckForApply>) => void) | null>(null)

  useEffect(() => {
    stateRef.current = state
  }, [state])

  useEffect(() => {
    const channel = createAvProjectionChannel(sessionId, (message) => {
      if (message.type !== 'command') return
      const result = applyOutputCommand(stateRef.current, message)
      if (!result.applied) return
      stateRef.current = result.state
      setState(result.state)
      if (shouldDeferOutputAck(result.state.command)) return
      const ack = outputAckForApply(result.state, true)
      if (ack) channel.send(ack)
    })
    sendRef.current = (ack) => {
      if (ack) channel.send(ack)
    }
    writeAvOutputPresence(sessionId, outputId)
    channel.send({ type: 'hello', sessionId, outputId, ready: true })
    const latest = channel.readLatestCommand()
    if (latest) {
      const result = applyOutputCommand(stateRef.current, latest)
      if (result.applied) {
        stateRef.current = result.state
        queueMicrotask(() => setState(result.state))
        if (!shouldDeferOutputAck(result.state.command)) {
          const ack = outputAckForApply(result.state, true)
          if (ack) channel.send(ack)
        }
      }
    }
    const heartbeat = window.setInterval(() => {
      writeAvOutputPresence(sessionId, outputId)
      channel.send({ type: 'heartbeat', sessionId, outputId, ready: true })
    }, AV_OUTPUT_HEARTBEAT_MS)
    return () => {
      window.clearInterval(heartbeat)
      removeAvOutputPresence(sessionId, outputId)
      channel.send({ type: 'goodbye', sessionId, outputId, ready: false })
      channel.close()
      sendRef.current = null
    }
  }, [outputId, sessionId])

  const command: AvProjectionCommand | null = state.command
  const shownRef = useRef(false)
  useEffect(() => {
    if (!command || shownRef.current || !isTauri() || new URLSearchParams(window.location.search).get('nativeDisplay') !== '1') return
    let cancelled = false
    let checking = false
    const check = async () => {
      if (cancelled || checking || document.querySelector('[data-av-background-pending]')) return
      checking = true
      const images = Array.from(document.querySelectorAll<HTMLImageElement>('.av-output-page img'))
      await Promise.all(images.map((image) => image.decode().catch(() => {})))
      if (!cancelled && !document.querySelector('[data-av-background-pending]')) {
        shownRef.current = true
        void invoke('presentation_ready').catch(() => { shownRef.current = false })
      }
      checking = false
    }
    const observer = new MutationObserver(() => void check())
    observer.observe(document.body, { childList: true, subtree: true, attributes: true })
    void check()
    return () => { cancelled = true; observer.disconnect() }
  }, [command])
  const view = command
    ? slideViewPropsFromCommand(command)
    : { contentText: '' }
  const screenState = command?.screenState ?? 'live'

  function onDoubleClick() {
    if (!allowFullscreenOnDblClick) return
    void document.documentElement.requestFullscreen?.()
  }

  return (
    <div
      className="av-output-page h-dvh w-dvw overflow-hidden bg-black"
      onDoubleClick={onDoubleClick}
      aria-label={t('player.av.outputAria')}
    >
      <AvSlideView
        contentText={view.contentText}
        contentLines={view.contentLines}
        markdown={view.markdown}
        deckPage={view.deckPage}
        countdownEndsAtMs={view.countdownEndsAtMs}
        onDeckPageStatus={(status) => {
          if (stateRef.current.command?.content.type !== 'deck_page') return
          if (stateRef.current.command.screenState !== 'live') return
          sendRef.current?.(
            outputAckForApply(
              stateRef.current,
              status === 'ready',
              status === 'error'
                ? { code: 'asset_failed', detail: 'Deck page could not be loaded.' }
                : undefined,
            ),
          )
        }}
        contentLayer={command?.contentLayer ?? DEFAULT_AV_PREFERENCES.contentLayer}
        backgroundLayer={command?.backgroundLayer ?? DEFAULT_AV_PREFERENCES.backgroundLayer}
        geometryOverlay={command?.geometryOverlay ?? DEFAULT_AV_PREFERENCES.geometryOverlay}
        geometryOverlayRotatedBackground={
          command?.geometryOverlayRotatedBackground ?? command?.geometryOverlayRotatedVideo ?? false
        }
        geometryOverlayOpacity={command?.geometryOverlayOpacity ?? (
          command == null
            ? DEFAULT_AV_PREFERENCES.geometryOverlayOpacity
            : command.geometryOverlayTransparency != null
              ? 100 - command.geometryOverlayTransparency
              : command.geometryOverlayGrayscale === true ? 100 : 70
        )}
        geometryOverlayColor={command?.geometryOverlayColor ?? (
          command == null
            ? DEFAULT_AV_PREFERENCES.geometryOverlayColor
            : command.geometryOverlayGrayscale === true ? 0 : 100
        )}
        geometryOverlaySize={command?.geometryOverlaySize ?? DEFAULT_AV_PREFERENCES.geometryOverlaySize}
        geometryOverlayThickness={command?.geometryOverlayThickness ?? DEFAULT_AV_PREFERENCES.geometryOverlayThickness}
        fallbackBackgroundLayer={command?.fallbackBackgroundLayer ?? command?.backgroundLayer}
        transition={command?.transition ?? DEFAULT_AV_PREFERENCES.transition}
        screenState={screenState}
      />
      {command && isTimedProjectionContent(command.content) ? (
        <AvProjectedRemoteLayer
          command={command}
          onAck={(
            applied: boolean,
            playback?: AvProjectionPlaybackAck,
            error?: AvProjectionAckError,
          ) => {
            if (!stateRef.current.command) return
            if (!isTimedProjectionContent(stateRef.current.command.content)) return
            sendRef.current?.(outputAckForApply(stateRef.current, applied, error, playback))
          }}
        />
      ) : null}
    </div>
  )
}
