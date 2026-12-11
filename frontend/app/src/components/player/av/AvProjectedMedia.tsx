import { invoke, isTauri } from '@tauri-apps/api/core'
import { useCallback, useEffect, useRef, useState } from 'react'

import {
  isSongTrackAssetId,
  mediaAssetDataUrl,
  songTrackDataUrl,
} from '@/api/media-upload'
import {
  AV_PLAYBACK_ERROR_AUTOPLAY,
  AV_PLAYBACK_ERROR_LOAD,
  mediaActionsForCommand,
  mediaErrorCode,
  playbackAckFromElement,
  playbackError,
  releaseMediaElement,
  shouldEmitPlaybackAck,
} from '@/lib/player/av-projection-playback'
import {
  isUploadedProjectionContent,
  type AvProjectionAckError,
  type AvProjectionCommand,
  type AvProjectionPlaybackAck,
} from '@/lib/player/av-projection-protocol'
import { cn } from '@/lib/utils'
import { readAvAudioRoute } from '@/lib/player/av-audio-route'

import './player-av.css'

type AvProjectedMediaProps = {
  command: AvProjectionCommand
  onAck: (
    applied: boolean,
    playback?: AvProjectionPlaybackAck,
    error?: AvProjectionAckError,
  ) => void
}

function elementSnapshot(
  el: HTMLMediaElement,
  status: AvProjectionPlaybackAck['status'],
  loop: boolean,
  volume = el.volume,
  muted = el.muted,
): AvProjectionPlaybackAck {
  const durationMs =
    Number.isFinite(el.duration) && el.duration > 0 ? Math.round(el.duration * 1000) : null
  const seekable = el.seekable
  const seekableStartMs = seekable.length > 0 ? Math.round(seekable.start(0) * 1000) : 0
  const seekableEndMs =
    seekable.length > 0 ? Math.round(seekable.end(seekable.length - 1) * 1000) : durationMs
  return playbackAckFromElement({
    status,
    currentTimeMs: Math.round((el.currentTime || 0) * 1000),
    durationMs,
    seekableStartMs,
    seekableEndMs,
    volume,
    muted,
    loop,
  })
}

export function AvProjectedMedia({ command, onAck }: AvProjectedMediaProps) {
  const content = isUploadedProjectionContent(command.content) ? command.content : null
  const mediaRef = useRef<HTMLVideoElement | HTMLAudioElement | null>(null)
  const lastAckRef = useRef<{ at: number; ack: AvProjectionPlaybackAck } | null>(null)
  const commandIdRef = useRef(command.commandId)
  const loopRef = useRef(command.playback?.loop === true)
  const volumeRef = useRef(command.playback?.volume ?? 1)
  const mutedRef = useRef(command.playback?.muted === true)
  const playGenRef = useRef(0)
  const audioRecoveryPendingRef = useRef(false)
  const audioErrorReportedRef = useRef(false)
  const endedRef = useRef(false)
  const onAckRef = useRef(onAck)
  const [endedAtCommandId, setEndedAtCommandId] = useState<number | null>(null)
  const nativeAudio = isTauri()
  const audioRouteKeyRef = useRef(JSON.stringify(readAvAudioRoute()))
  const hideVisual =
    content?.type === 'audio' ||
    command.screenState !== 'live' ||
    endedAtCommandId === command.commandId

  useEffect(() => {
    onAckRef.current = onAck
  }, [onAck])

  useEffect(() => {
    commandIdRef.current = command.commandId
    loopRef.current = command.playback?.loop === true
    volumeRef.current = command.playback?.volume ?? 1
    mutedRef.current = command.playback?.muted === true
  }, [command])

  const snapshot = useCallback((el: HTMLMediaElement, status: AvProjectionPlaybackAck['status'], loop: boolean) =>
    elementSnapshot(el, status, loop, nativeAudio ? volumeRef.current : el.volume, nativeAudio ? mutedRef.current : el.muted), [nativeAudio])

  const emitAck = (
    applied: boolean,
    playback: AvProjectionPlaybackAck | undefined,
    error: AvProjectionAckError | undefined,
    force: boolean,
  ) => {
    if (playback) {
      const now = Date.now()
      if (!shouldEmitPlaybackAck(lastAckRef.current, playback, now, force)) return
      lastAckRef.current = { at: now, ack: playback }
    }
    onAckRef.current(applied, playback, error)
  }

  useEffect(() => {
    const el = mediaRef.current
    if (!el) return

    const onTime = () => {
      if (endedRef.current) return
      emitAck(
        true,
        snapshot(el, el.paused ? 'paused' : 'playing', loopRef.current),
        undefined,
        false,
      )
    }
    const onPlaying = () => {
      endedRef.current = false
      setEndedAtCommandId(null)
      emitAck(true, snapshot(el, 'playing', loopRef.current), undefined, true)
    }
    const onPause = () => {
      if (endedRef.current) return
      emitAck(true, snapshot(el, 'paused', loopRef.current), undefined, true)
    }
    const onWaiting = () => {
      emitAck(true, snapshot(el, 'loading', loopRef.current), undefined, true)
    }
    const onEnded = () => {
      if (loopRef.current) {
        el.currentTime = 0
        if (nativeAudio) {
          void invoke('audio_control', { positionSeconds: 0, playing: true, volume: volumeRef.current, muted: mutedRef.current }).catch(() => {})
        }
        void el.play()
        return
      }
      endedRef.current = true
      setEndedAtCommandId(commandIdRef.current)
      const playbackSnapshot = snapshot(el, 'ended', loopRef.current)
      playGenRef.current += 1
      releaseMediaElement(el)
      emitAck(true, playbackSnapshot, undefined, true)
    }
    const onError = () => {
      emitAck(
        false,
        snapshot(el, 'error', loopRef.current),
        playbackError(mediaErrorCode(el), 'The media could not be played.'),
        true,
      )
    }

    el.addEventListener('timeupdate', onTime)
    el.addEventListener('durationchange', onTime)
    el.addEventListener('playing', onPlaying)
    el.addEventListener('pause', onPause)
    el.addEventListener('waiting', onWaiting)
    el.addEventListener('ended', onEnded)
    el.addEventListener('error', onError)
    return () => {
      el.removeEventListener('timeupdate', onTime)
      el.removeEventListener('durationchange', onTime)
      el.removeEventListener('playing', onPlaying)
      el.removeEventListener('pause', onPause)
      el.removeEventListener('waiting', onWaiting)
      el.removeEventListener('ended', onEnded)
      el.removeEventListener('error', onError)
    }
  }, [content?.type, nativeAudio, snapshot])

  useEffect(() => {
    const el = mediaRef.current
    if (!content) {
      releaseMediaElement(el)
      endedRef.current = false
      return
    }
    const actions = mediaActionsForCommand(command)
    if (!actions || !el) return

    if (actions.release) {
      playGenRef.current += 1
      releaseMediaElement(el)
      endedRef.current = false
      if (nativeAudio) void invoke('audio_control', { positionSeconds: null, playing: false, volume: 1, muted: true }).catch(() => {})
      return
    }

    const nextSrc = content.type === 'audio' && isSongTrackAssetId(content.assetId)
      ? songTrackDataUrl(content.mediaId)
      : mediaAssetDataUrl(content.mediaId, content.assetId)
    if (el.getAttribute('src') !== nextSrc) {
      endedRef.current = false
      lastAckRef.current = null
      el.src = nextSrc
    }
    el.volume = nativeAudio ? 0 : actions.volume
    el.muted = nativeAudio || actions.muted
    if (actions.seekMs != null) {
      const seekTo = actions.seekMs / 1000
      if (Number.isFinite(el.duration) && el.duration > 0) {
        el.currentTime = seekTo
      } else {
        const onMeta = () => {
          el.currentTime = seekTo
          el.removeEventListener('loadedmetadata', onMeta)
        }
        el.addEventListener('loadedmetadata', onMeta)
      }
    }
    if (actions.pause) {
      playGenRef.current += 1
      el.pause()
    }
    if (nativeAudio && (actions.pause || actions.seekMs != null || command.playback?.action === 'configure')) {
      void invoke('audio_control', {
        positionSeconds: actions.seekMs == null ? null : actions.seekMs / 1000,
        playing: actions.play || (!actions.pause && !el.paused),
        volume: actions.volume,
        muted: actions.muted,
      }).catch(() => {})
    }
    const shouldPlayNative = nativeAudio && command.playback?.action === 'configure' && !el.paused
    if ((actions.play || shouldPlayNative) && !endedRef.current) {
      const gen = ++playGenRef.current
      const commandId = command.commandId
      const start = async () => {
        try {
          if (nativeAudio) {
            const route = readAvAudioRoute()
            await playNativeAvMedia(content, {
              deviceId: route.deviceId,
              channelStart: route.channelStart,
              positionSeconds: actions.seekMs == null ? el.currentTime : actions.seekMs / 1000,
              volume: actions.volume,
              muted: actions.muted,
              playing: actions.play || !el.paused,
            })
            audioErrorReportedRef.current = false
          }
          await el.play()
        } catch (cause) {
          if (gen !== playGenRef.current) return
          if (commandIdRef.current !== commandId) return
          emitAck(
            false,
            snapshot(el, 'error', loopRef.current),
            playbackError(nativeAudio ? AV_PLAYBACK_ERROR_LOAD : AV_PLAYBACK_ERROR_AUTOPLAY, String(cause)),
            true,
          )
        }
      }
      void start()
    }

    return () => {
      playGenRef.current += 1
    }
  }, [command, content, nativeAudio, snapshot])

  useEffect(() => {
    if (!nativeAudio || !content) return
    const el = mediaRef.current
    if (!el) return
    const timer = window.setInterval(() => {
      void invoke<{ positionSeconds: number; playing: boolean; ended: boolean; error: boolean } | null>('audio_playback_state')
        .then((nativeState) => {
          if (!nativeState) {
            if (el.paused || audioRecoveryPendingRef.current) return
            audioRecoveryPendingRef.current = true
            const route = readAvAudioRoute()
            audioRouteKeyRef.current = JSON.stringify(route)
            void playNativeAvMedia(content, {
              deviceId: route.deviceId,
              channelStart: route.channelStart,
              positionSeconds: el.currentTime,
              volume: volumeRef.current,
              muted: mutedRef.current,
              playing: true,
            }).catch((cause) => {
              onAckRef.current(false, snapshot(el, 'error', loopRef.current), playbackError(AV_PLAYBACK_ERROR_LOAD, String(cause)))
            }).finally(() => { audioRecoveryPendingRef.current = false })
            return
          }
          if (nativeState.error) {
            if (!audioErrorReportedRef.current) {
              audioErrorReportedRef.current = true
              el.pause()
              onAckRef.current(false, snapshot(el, 'error', loopRef.current), playbackError(AV_PLAYBACK_ERROR_LOAD, 'The selected audio output is unavailable.'))
            }
            return
          }
          audioErrorReportedRef.current = false
          const route = readAvAudioRoute()
          const routeKey = JSON.stringify(route)
          if (routeKey !== audioRouteKeyRef.current) {
            audioRouteKeyRef.current = routeKey
            if (nativeState.playing) {
              void playNativeAvMedia(content, {
                deviceId: route.deviceId,
                channelStart: route.channelStart,
                positionSeconds: nativeState.positionSeconds,
                volume: volumeRef.current,
                muted: mutedRef.current,
                playing: true,
              }).catch((cause) => {
                onAckRef.current(false, snapshot(el, 'error', loopRef.current), playbackError(AV_PLAYBACK_ERROR_LOAD, String(cause)))
              })
            }
          }
          if (!nativeState.playing || el.paused || !Number.isFinite(nativeState.positionSeconds)) return
          if (Math.abs(el.currentTime - nativeState.positionSeconds) > 0.18) el.currentTime = nativeState.positionSeconds
        })
        .catch(() => {})
    }, 350)
    return () => window.clearInterval(timer)
  }, [nativeAudio, content, snapshot])

  useEffect(() => {
    const el = mediaRef.current
    return () => {
      playGenRef.current += 1
      releaseMediaElement(el)
      if (nativeAudio) void invoke('audio_stop').catch(() => {})
    }
  }, [nativeAudio])

  const setMediaRef = useCallback((el: HTMLVideoElement | HTMLAudioElement | null) => {
    mediaRef.current = el
  }, [])

  if (!content) return null

  return (
    <div
      className={cn('av-projected-media', hideVisual && 'av-projected-media--hidden')}
      data-testid="av-projected-media"
      data-kind={content.type}
      aria-hidden={hideVisual || undefined}
    >
      {content.type === 'video' ? (
        <video
          ref={setMediaRef}
          className="av-projected-media__element"
          poster={content.thumbnailAssetId
            ? mediaAssetDataUrl(content.mediaId, content.thumbnailAssetId)
            : undefined}
          playsInline
          preload="auto"
          data-testid="av-projected-video"
        />
      ) : (
        <audio
          ref={setMediaRef}
          className="av-projected-media__element av-projected-media__element--audio"
          preload="auto"
          data-testid="av-projected-audio"
        />
      )}
    </div>
  )
}

function playNativeAvMedia(
  content: AvProjectionCommand['content'],
  options: {
    deviceId: string | null
    channelStart: number
    positionSeconds: number
    volume: number
    muted: boolean
    playing: boolean
  },
): Promise<unknown> {
  if (content.type === 'audio' && isSongTrackAssetId(content.assetId)) {
    return invoke('audio_play_song_track', {
      request: { songId: content.mediaId, ...options },
    })
  }
  if (content.type === 'audio' || content.type === 'video') {
    return invoke('audio_play_uploaded_media', {
      request: {
        mediaId: content.mediaId,
        assetId: content.assetId,
        ...options,
      },
    })
  }
  return Promise.reject(new Error('Unsupported AV audio content.'))
}
