import { expect, it, vi } from 'vitest'
import { VitePWA } from 'vite-plugin-pwa'

import viteConfig from '../../vite.config'

vi.mock('vite-plugin-pwa', () => ({ VitePWA: vi.fn(() => []) }))

const config = viteConfig({ command: 'serve', mode: 'test' })
const denylist = vi.mocked(VitePWA).mock.calls[0]?.[0]?.workbox?.navigateFallbackDenylist ?? []
const proxies = Object.keys(config.server?.proxy ?? {})
  .filter((key) => key.startsWith('^'))
  .map((key) => new RegExp(key))
const pathProxies = Object.keys(config.server?.proxy ?? {}).filter((key) => !key.startsWith('^'))

it.each([
  '/oauth/authorize?response_type=code&state=example',
  '/oauth/token',
  '/oauth/revoke',
  '/auth/login/confirm',
])('routes %s to the backend in the PWA and dev server', (requestUrl) => {
  const url = new URL(requestUrl, 'https://app.example.test')
  expect(denylist.some((pattern) => pattern.test(url.pathname + url.search))).toBe(true)
  expect(
    proxies.some((pattern) => pattern.test(requestUrl)) ||
      pathProxies.some((prefix) => url.pathname.startsWith(prefix)),
  ).toBe(true)
})

it('keeps OAuth consent in the frontend', () => {
  const consentUrl = '/oauth/consent?request_id=example'
  expect(denylist.some((pattern) => pattern.test(consentUrl))).toBe(false)
  expect(proxies.some((pattern) => pattern.test(consentUrl))).toBe(false)
  expect(pathProxies.some((prefix) => consentUrl.startsWith(prefix))).toBe(false)
})

it('keeps the MCP login confirmation page in the frontend', () => {
  const confirmationUrl = '/oauth/login-confirm'
  expect(denylist.some((pattern) => pattern.test(confirmationUrl))).toBe(false)
  expect(proxies.some((pattern) => pattern.test(confirmationUrl))).toBe(false)
  expect(pathProxies.some((prefix) => confirmationUrl.startsWith(prefix))).toBe(false)
})
