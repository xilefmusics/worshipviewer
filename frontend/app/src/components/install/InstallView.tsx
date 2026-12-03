import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import {
  fetchDesktopInstallerCatalog,
  fetchDesktopInstallerManifest,
  type DesktopInstaller,
} from '@/api/installers'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { detectDesktopInstallerPlatform } from '@/lib/installer-platform'
import { usePwaInstall } from '@/pwa/pwa-install-context'

const appVersion = typeof __APP_VERSION__ === 'string' ? __APP_VERSION__ : '0.0.0-dev'
const manifestQueryKey = ['desktop-installers', appVersion] as const
const catalogQueryKey = ['desktop-installer-releases'] as const
const latestReleaseUrl = 'https://github.com/xilefmusics/worshipviewer/releases/latest'

function installerDownload(installer: DesktopInstaller, label: string) {
  return (
    <Button key={installer.id} asChild variant="outline" className="justify-start">
      <a href={installer.download_url} download>
        {label}
      </a>
    </Button>
  )
}

function isCliArchive(installer: DesktopInstaller) {
  return installer.format === 'cli_tar_gz' || installer.format === 'cli_zip'
}

function catalogInstallerLabel(
  installer: DesktopInstaller,
  t: ReturnType<typeof useTranslation>['t'],
) {
  const platform = {
    macos: t('install.platformMacos'),
    windows: t('install.platformWindows'),
    linux: t('install.platformLinux'),
  }[installer.platform]
  const architecture =
    installer.architecture === 'aarch64'
      ? t('install.archArm64')
      : installer.architecture === 'x64' || installer.architecture === 'amd64'
        ? t('install.archX64')
        : installer.architecture
  if (installer.format === 'cli_tar_gz' || installer.format === 'cli_zip') {
    const format = installer.format === 'cli_zip' ? '.zip' : '.tar.gz'
    return t('install.catalogCli', { platform, architecture, format })
  }
  const format = {
    dmg: 'DMG',
    nsis: 'NSIS',
    deb: '.deb',
    appimage: 'AppImage',
  }[installer.format]
  return t('install.catalogInstaller', { platform, architecture, format })
}

function nativeInstallerLabel(
  installer: DesktopInstaller,
  t: ReturnType<typeof useTranslation>['t'],
) {
  const labels: Record<string, string> = {
    'macos-aarch64-dmg': t('install.macAppleSilicon'),
    'macos-x64-dmg': t('install.macIntel'),
    'windows-x64-nsis': t('install.windowsDownload'),
    'linux-amd64-deb': t('install.linuxDeb'),
    'linux-amd64-appimage': t('install.linuxAppImage'),
  }
  return labels[installer.id] ?? catalogInstallerLabel(installer, t)
}

export function InstallView() {
  const { t } = useTranslation()
  const { openInstall } = usePwaInstall()
  const [showCatalog, setShowCatalog] = useState(false)
  const platform = detectDesktopInstallerPlatform()
  const { data: manifest } = useQuery({
    queryKey: manifestQueryKey,
    queryFn: fetchDesktopInstallerManifest,
    staleTime: 60_000,
    refetchInterval: (query) => {
      const status = query.state.data?.status
      return status === 'ready' || status === 'unavailable' ? false : 1_500
    },
  })
  const availableInstallers = (manifest?.installers ?? []).filter(
    (installer) => !isCliArchive(installer),
  )
  const platformInstallers = platform
    ? availableInstallers.filter((installer) => installer.platform === platform)
    : []
  const catalogQuery = useQuery({
    queryKey: [...catalogQueryKey, manifest?.status],
    queryFn: fetchDesktopInstallerCatalog,
    enabled:
      showCatalog || (manifest?.status !== 'checking' && platformInstallers.length === 0),
    staleTime: 10 * 60_000,
  })

  const catalog = catalogQuery.data
  const latestRelease =
    catalog?.releases.find((release) => release.version === catalog.current_version) ??
    catalog?.releases[0]
  const latestPlatformInstallers = latestRelease?.installers.filter(
    (installer) => installer.platform === platform && !isCliArchive(installer),
  ) ?? []
  const usingLatestRelease =
    platformInstallers.length === 0 && latestPlatformInstallers.length > 0
  const nativeInstallers =
    platformInstallers.length > 0 ? platformInstallers : latestPlatformInstallers
  const visibleInstallerIds = new Set(nativeInstallers.map((installer) => installer.id))
  const catalogReleases = (catalogQuery.data?.releases ?? [])
    .map((release) => ({
      ...release,
      isCurrent: release.version === catalogQuery.data?.current_version,
      installers: release.installers.filter(
        (installer) =>
          release.version !== catalogQuery.data?.current_version ||
          !visibleInstallerIds.has(installer.id),
      ),
    }))
    .filter((release) => release.installers.length > 0)
  const nativeBenefits = (
    <div className="mt-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-muted)]/30 p-3">
      <p className="text-sm font-semibold">{t('install.chooseThisIf')}</p>
      <ul className="mt-2 list-disc space-y-1 pl-5 text-sm text-[var(--color-muted-foreground)]">
        <li>{t('install.nativeBenefitOffline')}</li>
        <li>{t('install.nativeBenefitPresentation')}</li>
        <li>{t('install.nativeBenefitAudio')}</li>
      </ul>
    </div>
  )
  const pwaBenefits = (
    <div className="mt-2 rounded-lg border border-[var(--color-border)] bg-[var(--color-muted)]/30 p-3">
      <p className="text-sm font-semibold">{t('install.chooseThisIf')}</p>
      <ul className="mt-2 list-disc space-y-1 pl-5 text-sm text-[var(--color-muted-foreground)]">
        <li>{t('install.pwaBenefitSimple')}</li>
        <li>{t('install.pwaBenefitUpdates')}</li>
      </ul>
    </div>
  )

  return (
    <div className="flex w-full min-w-0 flex-col gap-4">
      <div className="flex flex-col items-center gap-2 py-2 text-center">
        <img
          src="/brand/icon-192.png"
          alt=""
          className="size-16 rounded-2xl shadow-[var(--shadow-elevated)]"
        />
        <h1 className="text-lg font-semibold text-[var(--color-foreground)]">
          {t('install.title')}
        </h1>
        <p className="text-sm text-[var(--color-muted-foreground)]">
          {t('install.description')}
        </p>
      </div>

      <div className="grid min-w-0 gap-4 md:grid-cols-2">
        <Card>
          <CardHeader className="p-4 pb-3">
            <p className="text-xs font-medium text-[var(--color-muted-foreground)]">
              {t('install.optionLabel', { number: 1 })}
            </p>
            <CardTitle className="flex items-center gap-2 text-base">
              {t('install.pwaTitle')}
            </CardTitle>
            <CardDescription>{t('install.pwaDescription')}</CardDescription>
            {pwaBenefits}
          </CardHeader>
          <CardContent className="flex flex-col items-start gap-3 p-4 pt-0">
            <p className="text-xs text-[var(--color-muted-foreground)]">
              {t('install.version', { version: appVersion })}
            </p>
            <Button type="button" onClick={openInstall}>
              {t('install.pwaAction')}
            </Button>
          </CardContent>
        </Card>

        {nativeInstallers.length > 0 ? (
          <Card>
            <CardHeader className="p-4 pb-3">
              <p className="text-xs font-medium text-[var(--color-muted-foreground)]">
                {t('install.optionLabel', { number: 2 })}
              </p>
              <CardTitle className="flex items-center gap-2 text-base">
                {t('install.nativeTitle')}
              </CardTitle>
              <CardDescription>{t('install.nativeDescription')}</CardDescription>
              {nativeBenefits}
            </CardHeader>
            <CardContent className="flex flex-col items-start gap-2 p-4 pt-0">
              <p className="text-xs text-[var(--color-muted-foreground)]">
                {usingLatestRelease
                  ? t('install.latestReleaseFallback', { version: latestRelease?.version })
                  : t('install.version', { version: manifest?.version ?? appVersion })}
              </p>
              {nativeInstallers.map((installer) =>
                installerDownload(installer, nativeInstallerLabel(installer, t)),
              )}
            </CardContent>
          </Card>
        ) : (
          <Card>
            <CardHeader className="p-4 pb-3">
              <p className="text-xs font-medium text-[var(--color-muted-foreground)]">
                {t('install.optionLabel', { number: 2 })}
              </p>
              <CardTitle className="text-base">{t('install.nativeTitle')}</CardTitle>
              <CardDescription>{t('install.nativeDescription')}</CardDescription>
              {nativeBenefits}
            </CardHeader>
            <CardContent className="flex flex-col items-start gap-3 p-4 pt-0">
              <p className="text-xs text-[var(--color-muted-foreground)]" aria-live="polite">
                {platform === null
                  ? t('install.unsupportedPlatform')
                  : catalogQuery.isFetching
                    ? t('install.checking')
                    : t('install.latestReleaseHelp')}
              </p>
              <Button asChild variant="outline">
                <a href={latestReleaseUrl}>{t('install.latestReleaseLink')}</a>
              </Button>
            </CardContent>
          </Card>
        )}
      </div>

      <details
        className="rounded-lg border border-[var(--color-border)] bg-[var(--color-card)] p-4"
        onToggle={(event) => setShowCatalog(event.currentTarget.open)}
      >
        <summary className="cursor-pointer text-sm font-medium text-[var(--color-foreground)]">
          {t('install.moreVersions')}
        </summary>
        <div className="mt-3 flex flex-col gap-3">
          <p className="text-xs text-[var(--color-muted-foreground)]">
            {t('install.moreVersionsDescription')}
          </p>
          {catalogQuery.isFetching ? (
            <p className="text-sm text-[var(--color-muted-foreground)]" aria-live="polite">
              {t('install.catalogLoading')}
            </p>
          ) : null}
          {catalogQuery.isError ? (
            <p className="text-sm text-[var(--color-muted-foreground)]" role="status">
              {t('install.catalogUnavailable')}
            </p>
          ) : null}
          {catalogReleases.map((release) => (
            <section key={release.version} className="flex flex-col gap-2">
              <h2 className="text-sm font-medium text-[var(--color-foreground)]">
                {t('install.releaseVersion', { version: release.version })}
                {release.isCurrent ? ` · ${t('install.currentRelease')}` : ''}
              </h2>
              <div className="flex flex-wrap gap-2">
                {release.installers.map((installer) =>
                  installerDownload(installer, catalogInstallerLabel(installer, t)),
                )}
              </div>
            </section>
          ))}
          {catalogQuery.data && catalogReleases.length === 0 ? (
            <p className="text-sm text-[var(--color-muted-foreground)]">
              {t('install.catalogEmpty')}
            </p>
          ) : null}
        </div>
      </details>
    </div>
  )
}
