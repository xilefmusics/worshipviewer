import { expect, it, vi } from 'vitest'
import { VitePWA } from 'vite-plugin-pwa'

import viteConfig from '../../vite.config'

vi.mock('vite-plugin-pwa', () => ({ VitePWA: vi.fn(() => []) }))

const config = viteConfig({ command: 'serve', mode: 'test' })
const denylist = vi.mocked(VitePWA).mock.calls[0]?.[0]?.workbox?.navigateFallbackDenylist ?? []
const proxies = Object.keys(config.server?.proxy ?? {})
  .filter((key) => key.startsWith('^'))
  .map((key) => new RegExp(key))

it.each([
  '/oauth/authorize?response_type=code&state=example',
  '/oauth/token',
  '/oauth/revoke',
])('routes %s to the backend in the PWA and dev server', (requestUrl) => {
  const url = new URL(requestUrl, 'https://app.example.test')
  expect(denylist.some((pattern) => pattern.test(url.pathname + url.search))).toBe(true)
  expect(proxies.some((pattern) => pattern.test(requestUrl))).toBe(true)
})

it('keeps OAuth consent in the frontend', () => {
  const consentUrl = '/oauth/consent?request_id=example'
  expect(denylist.some((pattern) => pattern.test(consentUrl))).toBe(false)
  expect(proxies.some((pattern) => pattern.test(consentUrl))).toBe(false)
})
