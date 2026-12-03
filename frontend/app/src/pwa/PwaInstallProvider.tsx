import * as Dialog from '@radix-ui/react-dialog'
import { AnimatePresence, motion, useReducedMotion } from 'motion/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  detectBrowser,
  detectOperatingSystem,
  isAndroidChrome,
  isAndroidFirefox,
  isIosOrIpadosDevice,
  isMacDesktopSafari,
  type OperatingSystem,
} from '@/lib/platform'
import { cn } from '@/lib/utils'
import {
  resolvePwaInstallAction,
  type PwaInstallHelpKind,
} from '@/pwa/pwa-install-action'
import { PwaInstallContext } from '@/pwa/pwa-install-context'

export function PwaInstallProvider({ children }: { children: React.ReactNode }) {
  const { t } = useTranslation()
  const shouldReduceMotion = useReducedMotion()
  const [helpOpen, setHelpOpen] = useState(false)
  const [helpKind, setHelpKind] = useState<PwaInstallHelpKind>('generic')
  const [dragOffset, setDragOffset] = useState(0)
  const [sheetDragging, setSheetDragging] = useState(false)
  const pointerStartY = useRef<number | null>(null)
  const dragSessionActive = useRef(false)
  const deferredPromptRef = useRef<BeforeInstallPromptEvent | null>(null)

  const isIos = useMemo(() => isIosOrIpadosDevice(), [])
  const isMacSafari = useMemo(() => isMacDesktopSafari(), [])
  const androidChrome = useMemo(() => isAndroidChrome(), [])
  const androidFirefox = useMemo(() => isAndroidFirefox(), [])
  const browser = useMemo(() => detectBrowser(), [])
  const operatingSystem = useMemo(() => detectOperatingSystem(), [])

  useEffect(() => {
    const onBip = (e: Event) => {
      e.preventDefault()
      deferredPromptRef.current = e as BeforeInstallPromptEvent
    }
    globalThis.window.addEventListener('beforeinstallprompt', onBip)
    return () => globalThis.window.removeEventListener('beforeinstallprompt', onBip)
  }, [])

  const openInstall = useCallback(async () => {
    const action = resolvePwaInstallAction({
      isIos,
      isMacSafari,
      isAndroidChrome: androidChrome,
      isAndroidFirefox: androidFirefox,
      hasNativePrompt: Boolean(deferredPromptRef.current),
      browser,
      operatingSystem,
    })
    if (action.type === 'native-prompt') {
      const p = deferredPromptRef.current
      if (!p) {
        setHelpKind(androidChrome ? 'androidChrome' : 'generic')
        setHelpOpen(true)
        return
      }
      void p.prompt()
      void p.userChoice.finally(() => {
        deferredPromptRef.current = null
      })
      return
    }
    setHelpKind(action.kind)
    setHelpOpen(true)
  }, [androidChrome, androidFirefox, browser, isIos, isMacSafari, operatingSystem])

  const value = useMemo(() => ({ openInstall }), [openInstall])

  const onHelpOpenChange = useCallback((open: boolean) => {
    setHelpOpen(open)
    if (!open) {
      dragSessionActive.current = false
      setSheetDragging(false)
      setDragOffset(0)
    }
  }, [])

  return (
    <PwaInstallContext.Provider value={value}>
      {children}
      <Dialog.Root open={helpOpen} onOpenChange={onHelpOpenChange}>
        <Dialog.Portal forceMount>
          <AnimatePresence>
            {helpOpen ? (
              <>
                <Dialog.Overlay forceMount asChild>
                  <motion.div
                    className="fixed inset-0 z-50 bg-black/40"
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    exit={{ opacity: 0 }}
                    transition={{ duration: shouldReduceMotion ? 0 : 0.18 }}
                  />
                </Dialog.Overlay>
                <Dialog.Content forceMount asChild aria-describedby={undefined}>
                  <motion.div
                    className={cn(
                      'fixed inset-x-0 bottom-0 z-50 grid w-full max-h-[90vh] gap-4 overflow-y-auto rounded-t-2xl border border-[var(--color-border)] bg-[var(--color-surface)] p-6 text-[var(--color-foreground)] shadow-[var(--shadow-elevated)]',
                    )}
                    initial={{ y: shouldReduceMotion ? 0 : '100%' }}
                    animate={sheetDragging ? { y: dragOffset } : { y: 0 }}
                    exit={{ y: shouldReduceMotion ? 0 : '100%' }}
                    transition={
                      sheetDragging
                        ? { duration: 0 }
                        : { type: 'spring', stiffness: 420, damping: 36, mass: 0.9 }
                    }
                  >
                    <div
                      className="mx-auto h-1.5 w-12 rounded-full bg-[var(--color-muted)]"
                      style={{ touchAction: 'none' }}
                      onPointerDown={(event) => {
                        event.currentTarget.setPointerCapture(event.pointerId)
                        pointerStartY.current = event.clientY
                        dragSessionActive.current = true
                        setSheetDragging(true)
                        setDragOffset(0)
                      }}
                      onPointerMove={(event) => {
                        if (!dragSessionActive.current || pointerStartY.current === null) {
                          return
                        }
                        const nextOffset = Math.max(0, event.clientY - pointerStartY.current)
                        setDragOffset(nextOffset)
                      }}
                      onPointerUp={() => {
                        if (!dragSessionActive.current) {
                          return
                        }
                        dragSessionActive.current = false
                        setSheetDragging(false)
                        pointerStartY.current = null
                        if (dragOffset > 90) {
                          onHelpOpenChange(false)
                          setDragOffset(0)
                          return
                        }
                        setDragOffset(0)
                      }}
                      onPointerCancel={() => {
                        dragSessionActive.current = false
                        setSheetDragging(false)
                        pointerStartY.current = null
                        setDragOffset(0)
                      }}
                    />
                    <InstallHelpCopy
                      kind={helpKind}
                      browser={browser}
                      operatingSystem={operatingSystem}
                    />
                    <div className="flex justify-end">
                      <Dialog.Close asChild>
                        <Button type="button" variant="outline">
                          {t('pwa.install.close')}
                        </Button>
                      </Dialog.Close>
                    </div>
                  </motion.div>
                </Dialog.Content>
              </>
            ) : null}
          </AnimatePresence>
        </Dialog.Portal>
      </Dialog.Root>
    </PwaInstallContext.Provider>
  )
}
function InstallHelpCopy({
  kind,
  browser,
  operatingSystem,
}: {
  kind: PwaInstallHelpKind
  browser: string
  operatingSystem: OperatingSystem
}) {
  const { t } = useTranslation()
  const titleClass = 'text-base font-semibold text-[var(--color-foreground)]'
  const stepsClass = 'list-decimal space-y-2 pl-5 text-sm text-[var(--color-foreground)]'
  const bodyClass = 'text-sm text-[var(--color-muted-foreground)]'
  const operatingSystemName = t(`about.operatingSystems.${operatingSystem}`)
  const recommendedBrowser = t(`pwa.install.recommendedBrowsers.${operatingSystem}`)

  if (kind === 'ios') {
    return (
      <>
        <Dialog.Title className={titleClass}>{t('pwa.install.iosTitle')}</Dialog.Title>
        {browser === 'Safari' ? null : (
          <p className={bodyClass}>{t('pwa.install.iosRecommendation', { browser })}</p>
        )}
        <ol className={stepsClass}>
          <li>{t('pwa.install.iosStep1')}</li>
          <li>{t('pwa.install.iosStep2')}</li>
          <li>{t('pwa.install.iosStep3')}</li>
        </ol>
      </>
    )
  }
  if (kind === 'androidChrome') {
    return (
      <>
        <Dialog.Title className={titleClass}>{t('pwa.install.androidChromeTitle')}</Dialog.Title>
        <ol className={stepsClass}>
          <li>{t('pwa.install.androidChromeStep1')}</li>
          <li>{t('pwa.install.androidChromeStep2')}</li>
          <li>{t('pwa.install.androidChromeStep3')}</li>
        </ol>
      </>
    )
  }
  if (kind === 'androidFirefox') {
    return (
      <>
        <Dialog.Title className={titleClass}>{t('pwa.install.androidFirefoxTitle')}</Dialog.Title>
        <ol className={stepsClass}>
          <li>{t('pwa.install.androidFirefoxStep1')}</li>
          <li>{t('pwa.install.androidFirefoxStep2')}</li>
          <li>{t('pwa.install.androidFirefoxStep3')}</li>
        </ol>
      </>
    )
  }
  if (kind === 'androidOther') {
    return (
      <>
        <Dialog.Title className={titleClass}>{t('pwa.install.androidOtherTitle')}</Dialog.Title>
        <p className={bodyClass}>{t('pwa.install.androidOtherBody', { browser })}</p>
      </>
    )
  }
  if (kind === 'safariMac') {
    return (
      <>
        <Dialog.Title className={titleClass}>{t('pwa.install.safariMacTitle')}</Dialog.Title>
        <p className={bodyClass}>{t('pwa.install.safariMacBody')}</p>
      </>
    )
  }
  if (kind === 'desktopChrome') {
    return (
      <>
        <Dialog.Title className={titleClass}>
          {t('pwa.install.desktopChromeTitle', { operatingSystem: operatingSystemName })}
        </Dialog.Title>
        <ol className={stepsClass}>
          <li>{t('pwa.install.desktopChromeStep1')}</li>
          <li>{t('pwa.install.desktopChromeStep2')}</li>
          <li>{t('pwa.install.desktopChromeStep3')}</li>
        </ol>
      </>
    )
  }
  if (kind === 'desktopEdge') {
    return (
      <>
        <Dialog.Title className={titleClass}>
          {t('pwa.install.desktopEdgeTitle', { operatingSystem: operatingSystemName })}
        </Dialog.Title>
        <ol className={stepsClass}>
          <li>{t('pwa.install.desktopEdgeStep1')}</li>
          <li>{t('pwa.install.desktopEdgeStep2')}</li>
          <li>{t('pwa.install.desktopEdgeStep3')}</li>
        </ol>
      </>
    )
  }
  if (kind === 'desktopOther') {
    return (
      <>
        <Dialog.Title className={titleClass}>{t('pwa.install.desktopOtherTitle')}</Dialog.Title>
        <p className={bodyClass}>
          {t('pwa.install.desktopOtherBody', {
            operatingSystem: operatingSystemName,
            recommendedBrowser,
          })}
        </p>
      </>
    )
  }
  return (
    <>
      <Dialog.Title className={titleClass}>{t('pwa.install.genericTitle')}</Dialog.Title>
      <p className={bodyClass}>{t('pwa.install.genericBody')}</p>
    </>
  )
}
