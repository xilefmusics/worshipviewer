import type { OperatingSystem } from '@/lib/platform'

export type PwaInstallHelpKind =
  | 'ios'
  | 'safariMac'
  | 'androidChrome'
  | 'androidFirefox'
  | 'androidOther'
  | 'desktopChrome'
  | 'desktopEdge'
  | 'desktopOther'
  | 'generic'

export type PwaInstallAction =
  | { type: 'native-prompt' }
  | { type: 'help'; kind: PwaInstallHelpKind }

/** Choose native Chromium install vs an in-app help sheet. */
export function resolvePwaInstallAction(input: {
  isIos: boolean
  isMacSafari: boolean
  isAndroidChrome: boolean
  isAndroidFirefox: boolean
  hasNativePrompt: boolean
  operatingSystem?: OperatingSystem
  browser?: string
}): PwaInstallAction {
  if (input.isIos) {
    return { type: 'help', kind: 'ios' }
  }
  if (input.isMacSafari) {
    return { type: 'help', kind: 'safariMac' }
  }
  if (input.isAndroidFirefox) {
    return { type: 'help', kind: 'androidFirefox' }
  }
  if (input.hasNativePrompt) {
    return { type: 'native-prompt' }
  }
  if (input.isAndroidChrome) {
    return { type: 'help', kind: 'androidChrome' }
  }
  if (input.operatingSystem === 'android') {
    return { type: 'help', kind: 'androidOther' }
  }
  if (
    input.operatingSystem === 'windows' ||
    input.operatingSystem === 'macos' ||
    input.operatingSystem === 'linux' ||
    input.operatingSystem === 'chromeos'
  ) {
    if (input.browser === 'Chrome' || input.browser === 'Chromium') {
      return { type: 'help', kind: 'desktopChrome' }
    }
    if (input.browser === 'Edge') {
      return { type: 'help', kind: 'desktopEdge' }
    }
    return { type: 'help', kind: 'desktopOther' }
  }
  return { type: 'help', kind: 'generic' }
}
