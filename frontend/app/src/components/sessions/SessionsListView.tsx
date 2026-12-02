import { useMutation, useQueryClient } from '@tanstack/react-query'
import { motion, useReducedMotion } from 'motion/react'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { api } from '@/api/client'
import { problemMessageFromBody } from '@/api/problem'
import type { SessionBody } from '@/api/teams-sessions-fetch'
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { useHubScrollContainerRef } from '@/context/HubScrollContainerContext'
import { useCurrentSessionCredential } from '@/hooks/useCurrentSessionCredential'
import { useOnline } from '@/hooks/use-online'
import { useSessionsList } from '@/hooks/useSessionsList'
import { useSessionsMetrics } from '@/hooks/useSessionsMetrics'
import { observeElementIntersection } from '@/lib/browser-apis'
import { readSsoSessionIdFromDocumentCookie } from '@/lib/sso-session-cookie'
import { sessionMetricsKey, sessionsListRootKey } from '@/lib/teams-sessions-keys'

export function ConnectedDevicesSettings() {
  const { t } = useTranslation()
  const online = useOnline()
  const queryClient = useQueryClient()
  const reduceMotion = useReducedMotion()
  const scrollRef = useHubScrollContainerRef()
  const sentinelRef = useRef<HTMLDivElement>(null)
  const [now, setNow] = useState(() => Date.now())

  const {
    data,
    error,
    isPending,
    isFetchingNextPage,
    hasNextPage,
    fetchNextPage,
    refetch,
  } = useSessionsList()

  const { data: currentFromApi, isSuccess: currentFromApiSucceeded } =
    useCurrentSessionCredential()

  const items = useMemo(
    () => (data?.pages ?? []).flatMap((p) => p.items) as SessionBody[],
    [data?.pages],
  )

  const sessionIds = useMemo(() => items.map((s) => s.id), [items])
  const metricsBySessionId = useSessionsMetrics(sessionIds)

  const cookieSessionId = useMemo(() => readSsoSessionIdFromDocumentCookie(), [])
  const resolvedCurrentSessionId =
    cookieSessionId ?? currentFromApi?.id ?? null
  /** HttpOnly disclaimer only when neither cookie nor `/sessions/current` gives an id */
  const showCurrentUnknownHint =
    !cookieSessionId &&
    items.length > 0 &&
    currentFromApiSucceeded &&
    resolvedCurrentSessionId === null

  const [revokeTarget, setRevokeTarget] = useState<SessionBody | null>(null)

  const deleteSession = useMutation({
    mutationFn: async (id: string) => {
      const { error, response } = await api.DELETE('/api/v1/users/me/sessions/{id}', {
        params: { path: { id } },
      })
      if (!response.ok && response.status !== 204) {
        throw new Error(problemMessageFromBody(error, t('sessions.disconnectFailed')))
      }
    },
    onSuccess: (_data, revokedId) => {
      void queryClient.invalidateQueries({ queryKey: sessionsListRootKey })
      queryClient.removeQueries({ queryKey: sessionMetricsKey(revokedId) })
      setRevokeTarget(null)
    },
  })

  useEffect(() => {
    const interval = globalThis.setInterval(() => setNow(Date.now()), 60_000)
    return () => globalThis.clearInterval(interval)
  }, [])

  useEffect(() => {
    const root = scrollRef.current
    const sentinel = sentinelRef.current
    if (!root || !sentinel) return
    return observeElementIntersection(
      sentinel,
      (entries) => {
        if (entries[0]?.isIntersecting && hasNextPage && !isFetchingNextPage) {
          void fetchNextPage()
        }
      },
      { root, rootMargin: '120px' },
    )
  }, [hasNextPage, isFetchingNextPage, fetchNextPage, items.length, scrollRef])

  const showSkeleton = isPending && !data
  const errorText =
    error instanceof Error && error.message.trim() ? error.message : t('hub.error.body')

  function sessionDuration(createdAt: string): string {
    const elapsedMinutes = Math.max(1, Math.floor((now - Date.parse(createdAt)) / 60_000))
    if (elapsedMinutes >= 24 * 60) {
      return t('sessions.duration.days', { count: Math.floor(elapsedMinutes / (24 * 60)) })
    }
    if (elapsedMinutes >= 60) {
      return t('sessions.duration.hours', { count: Math.floor(elapsedMinutes / 60) })
    }
    return t('sessions.duration.minutes', { count: elapsedMinutes })
  }

  return (
    <>
      <Card>
        <CardHeader className="p-4 pb-3">
          <CardTitle className="text-base">{t('sessions.connectedDevicesTitle')}</CardTitle>
          <CardDescription>{t('sessions.connectedDevicesDescription')}</CardDescription>
        </CardHeader>
        <CardContent className="p-4 pt-0">
        {!error && !showSkeleton && showCurrentUnknownHint ? (
          <p className="mb-3 rounded-md border border-[var(--color-border)] bg-[var(--color-muted)]/35 px-3 py-2 text-xs text-[var(--color-muted-foreground)]">
            {t('sessions.currentUnknownHint')}
          </p>
        ) : null}

        {error ? (
          <motion.div
            className="flex flex-col items-center gap-3 py-8 text-center"
            initial={reduceMotion ? false : { opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            transition={reduceMotion ? { duration: 0 } : { duration: 0.22, ease: [0.25, 0.1, 0.25, 1] }}
          >
            <p className="text-sm text-[var(--color-muted-foreground)]">{errorText}</p>
            <Button type="button" variant="outline" onClick={() => void refetch()}>
              {t('hub.error.retry')}
            </Button>
          </motion.div>
        ) : null}

        {showSkeleton ? (
          <div className="flex flex-col gap-2">
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className="h-16 animate-pulse rounded-lg bg-[var(--color-muted)]" />
            ))}
          </div>
        ) : null}

        {!error && !showSkeleton && items.length === 0 ? (
          <motion.div
            className="flex flex-col items-center gap-3 py-8 text-center"
            initial={reduceMotion ? false : { opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            transition={reduceMotion ? { duration: 0 } : { duration: 0.24, ease: [0.25, 0.1, 0.25, 1] }}
          >
            {!online ? (
              <p className="text-sm text-[var(--color-muted-foreground)]">{t('hub.empty.offlineNone')}</p>
            ) : (
              <p className="text-sm text-[var(--color-muted-foreground)]">{t('sessions.empty')}</p>
            )}
          </motion.div>
        ) : null}

        {!error && !showSkeleton && items.length > 0 ? (
          <ul className="flex flex-col divide-y divide-[var(--color-border)]">
            {items.map((s) => {
              const isThisDevice =
                resolvedCurrentSessionId !== null && s.id === resolvedCurrentSessionId
              const metricSlot = metricsBySessionId[s.id]
              const deviceType = s.client_info?.device_type
              const browser = s.client_info?.browser
              const os = s.client_info?.operating_system === 'iOS'
                ? t('about.operatingSystems.ios')
                : s.client_info?.operating_system
              const client = browser === 'Native' ? t('sessions.nativeApp') : browser
              const deviceTitle = client && os
                ? t('sessions.clientOnOs', { client, os })
                : client || os || (deviceType
                  ? t(`sessions.deviceType.${deviceType}`)
                  : t('sessions.deviceType.unknown'))
              return (
              <li
                key={s.id}
                className="flex flex-wrap items-center justify-between gap-3 py-3 first:pt-0 last:pb-0"
              >
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <p className="text-sm font-medium text-[var(--color-foreground)]">{deviceTitle}</p>
                    {isThisDevice ? (
                      <span className="inline-flex items-center rounded-full bg-[var(--color-primary)] px-2 py-0.5 text-[0.65rem] font-semibold uppercase tracking-wide text-[var(--color-primary-foreground)]">
                        {t('sessions.thisDevice')}
                      </span>
                    ) : null}
                  </div>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {t('sessions.browser')}: {s.client_info?.browser === 'Native' ? t('about.nativePlatform') : s.client_info?.browser || t('sessions.unknownValue')}
                  </p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {t('sessions.operatingSystem')}: {s.client_info?.operating_system === 'iOS' ? t('about.operatingSystems.ios') : s.client_info?.operating_system || t('sessions.unknownValue')}
                  </p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {t('sessions.openFor', { duration: sessionDuration(s.created_at) })}
                  </p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {t('sessions.started', { when: new Date(s.created_at).toLocaleString() })}
                  </p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {t('sessions.expires', { when: new Date(s.expires_at).toLocaleString() })}
                  </p>
                  <p className="text-xs text-[var(--color-muted-foreground)]">
                    {metricSlot?.isPending ? (
                      t('common.load')
                    ) : metricSlot?.isError ? (
                      t('sessions.lastUsedUnavailable')
                    ) : metricSlot?.metrics?.last_used_at ? (
                      t('sessions.lastUsed', {
                        when: new Date(metricSlot.metrics.last_used_at).toLocaleString(),
                      })
                    ) : (
                      t('sessions.lastUsedNever')
                    )}
                  </p>
                </div>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="shrink-0"
                  disabled={!online}
                  title={!online ? t('hub.createOfflineHint') : undefined}
                  onClick={() => setRevokeTarget(s)}
                >
                  {t('sessions.disconnect')}
                </Button>
              </li>
            )})}
          </ul>
        ) : null}

        <div ref={sentinelRef} className="h-1 w-full" aria-hidden />
        {hasNextPage && !isFetchingNextPage && items.length > 0 ? (
          <div className="flex justify-center pt-3">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!online}
              title={!online ? t('hub.createOfflineHint') : undefined}
              onClick={() => void fetchNextPage()}
            >
              {t('hub.loadMore')}
            </Button>
          </div>
        ) : null}
        {isFetchingNextPage ? (
          <p className="pt-3 text-center text-xs text-[var(--color-muted-foreground)]">
            {t('common.load')}
          </p>
        ) : null}
        </CardContent>
      </Card>

      <AlertDialog
        open={revokeTarget !== null}
        onOpenChange={(open) => {
          if (!open) setRevokeTarget(null)
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t('sessions.disconnectTitle')}</AlertDialogTitle>
            <AlertDialogDescription>{t('sessions.disconnectBody')}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t('hub.delete.cancel')}</AlertDialogCancel>
            <Button
              type="button"
              variant="default"
              className="bg-[var(--color-destructive)] text-[var(--color-destructive-foreground)] hover:opacity-90"
              disabled={deleteSession.isPending || !online}
              title={!online ? t('hub.createOfflineHint') : undefined}
              onClick={() => {
                if (!revokeTarget) return
                void deleteSession.mutateAsync(revokeTarget.id)
              }}
            >
              {deleteSession.isPending ? t('common.load') : t('sessions.disconnectConfirm')}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  )
}
