import { useQueryClient } from '@tanstack/react-query'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { Song } from '@/api/songs-detail'
import {
  deleteSongTrack,
  patchSongTrack,
  uploadSongTrack,
  type SongTrack,
} from '@/api/song-tracks'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { songDetailQueryKey } from '@/lib/setlist-detail-key'

function parseOffset(value: string): number | null {
  if (!/^-?\d+$/.test(value)) return null
  const parsed = Number(value)
  return Number.isSafeInteger(parsed) ? parsed : null
}

export function SongTrackEditor({
  songId,
  track,
  disabled,
}: {
  songId: string
  track: SongTrack | null | undefined
  disabled: boolean
}) {
  return (
    <SongTrackEditorForm
      key={`${songId}:${track?.id ?? 'none'}`}
      songId={songId}
      track={track}
      disabled={disabled}
    />
  )
}

function SongTrackEditorForm({
  songId,
  track,
  disabled,
}: {
  songId: string
  track: SongTrack | null | undefined
  disabled: boolean
}) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const inputRef = useRef<HTMLInputElement>(null)
  const [offsetSamples, setOffsetSamples] = useState(String(track?.offset_samples ?? 0))
  const [firstSectionOffsetBeats, setFirstSectionOffsetBeats] = useState(
    String(track?.first_section_offset_beats ?? 0),
  )
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)

  function updateSongTrack(next: SongTrack | null) {
    queryClient.setQueryData<Song>(songDetailQueryKey(songId), (current) => {
      if (!current) return current
      if (next) return { ...current, track: next }
      const updated = { ...current }
      delete updated.track
      return updated
    })
  }

  async function onFileSelected(file: File | undefined) {
    if (!file) return
    setError(null)
    const offset = parseOffset(offsetSamples)
    const sectionOffset = parseOffset(firstSectionOffsetBeats)
    if (offset == null || sectionOffset == null) {
      setError(t('songs.editor.trackOffsetInvalid'))
      return
    }
    setBusy(true)
    setProgress(0)
    try {
      const next = await uploadSongTrack({
        songId,
        file,
        offsetSamples: offset,
        ...(sectionOffset === 0 ? {} : { firstSectionOffsetBeats: sectionOffset }),
        onProgress: setProgress,
      })
      updateSongTrack(next)
    } catch (cause) {
      const reason = cause instanceof Error ? cause.message : String(cause)
      setError(reason === 'track_must_be_mp3' ? t('songs.editor.trackOnlyMp3') : reason)
    } finally {
      setBusy(false)
      setProgress(null)
      if (inputRef.current) inputRef.current.value = ''
    }
  }

  async function saveOffsets() {
    if (!track || busy) return
    const offset = parseOffset(offsetSamples)
    const sectionOffset = parseOffset(firstSectionOffsetBeats)
    if (offset == null || sectionOffset == null) {
      setError(t('songs.editor.trackOffsetInvalid'))
      return
    }
    if (
      offset === track.offset_samples &&
      sectionOffset === track.first_section_offset_beats
    ) return
    setError(null)
    setBusy(true)
    try {
      const updated = sectionOffset === track.first_section_offset_beats
        ? await patchSongTrack(queryClient, songId, offset)
        : await patchSongTrack(queryClient, songId, offset, sectionOffset)
      updateSongTrack(updated)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(false)
    }
  }

  async function removeTrack() {
    if (!track || busy) return
    setError(null)
    setBusy(true)
    try {
      await deleteSongTrack(queryClient, songId)
      updateSongTrack(null)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(false)
    }
  }

  return (
    <section className="grid gap-3 rounded-lg border border-[var(--color-border)] bg-[var(--color-surface)] p-3">
      <div>
        <h2 className="text-sm font-semibold">{t('songs.editor.trackTitle')}</h2>
        <p className="mt-1 text-xs text-[var(--color-muted-foreground)]">
          {track
            ? t('songs.editor.trackDetails', {
                format: track.format.toUpperCase(),
                sampleRate: track.sample_rate_hz,
              })
            : t('songs.editor.trackEmpty')}
        </p>
      </div>

      <label className="grid gap-1 text-sm">
        <span>{t('songs.editor.trackOffsetLabel')}</span>
        <Input
          inputMode="decimal"
          type="number"
          step={1}
          value={offsetSamples}
          disabled={disabled || busy}
          aria-invalid={error === t('songs.editor.trackOffsetInvalid')}
          onChange={(event) => setOffsetSamples(event.target.value)}
          onBlur={() => void saveOffsets()}
        />
        <span className="text-xs text-[var(--color-muted-foreground)]">
          {t('songs.editor.trackOffsetHelp')}
        </span>
      </label>

      <label className="grid gap-1 text-sm">
        <span>{t('songs.editor.trackFirstSectionOffsetLabel')}</span>
        <Input
          inputMode="decimal"
          type="number"
          step={1}
          value={firstSectionOffsetBeats}
          disabled={disabled || busy}
          aria-invalid={error === t('songs.editor.trackOffsetInvalid')}
          onChange={(event) => setFirstSectionOffsetBeats(event.target.value)}
          onBlur={() => void saveOffsets()}
        />
        <span className="text-xs text-[var(--color-muted-foreground)]">
          {t('songs.editor.trackFirstSectionOffsetHelp')}
        </span>
      </label>

      <div className="flex flex-wrap gap-2">
        <input
          ref={inputRef}
          type="file"
          accept=".mp3,audio/mpeg"
          className="sr-only"
          disabled={disabled || busy}
          aria-label={t('songs.editor.trackChoose')}
          onChange={(event) => void onFileSelected(event.currentTarget.files?.[0])}
        />
        <Button
          type="button"
          variant="outline"
          disabled={disabled || busy}
          onClick={() => inputRef.current?.click()}
        >
          {busy && progress != null
            ? t('songs.editor.trackUploading', { percent: Math.round(progress * 100) })
            : track
              ? t('songs.editor.trackChange')
              : t('songs.editor.trackChoose')}
        </Button>
        {track ? (
          <Button type="button" variant="outline" disabled={disabled || busy} onClick={() => void removeTrack()}>
            {t('songs.editor.trackRemove')}
          </Button>
        ) : null}
      </div>

      {error ? <p role="alert" className="text-sm text-[var(--color-danger)]">{error}</p> : null}
    </section>
  )
}
