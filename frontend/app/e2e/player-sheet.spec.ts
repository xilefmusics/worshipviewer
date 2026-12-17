import { expect, test, uniqueToken } from './fixtures/auth'
import { gotoEn } from './helpers'

import { MINIMAL_SONG_DATA } from './fixtures/api'

async function openPlayer(page: import('@playwright/test').Page, seed: import('./fixtures/api').SeedClient, token: string) {
  const coll = await seed.createCollection({ title: `${token}-c` })
  const song = await seed.createSong({ collection: coll.id, title: `${token}-player` })
  await seed.patchSong(song.id, {
    data: {
      ...MINIMAL_SONG_DATA,
      titles: [`${token}-player`],
      key: { level: 0 },
      tempo: 66,
      time: [4, 4],
    },
  })
  await seed.patchCollection(coll.id, [song.id])
  await gotoEn(page, `/player?type=collection&id=${coll.id}&index=0&mode=sheet`)
  return { coll, song }
}

test('opening player settings with only the click running', async ({ page, seed }) => {
  await openPlayer(page, seed, uniqueToken('click-settings'))
  await page.getByRole('button', { name: 'Start click' }).click()
  await expect(page.getByRole('button', { name: 'Stop click' })).toBeVisible()
  await page.locator('body').click({ position: { x: 640, y: 400 } })
  await page.getByRole('link', { name: 'Player settings' }).click()
  await expect(page.locator('#settings-panel-player')).toBeVisible()
})

for (const viewportWidth of [959, 375, 320]) {
  test(`sheet audio controls stay in one row at ${viewportWidth}px`, async ({ page, seed }) => {
    const token = uniqueToken('audio')
    await page.setViewportSize({ width: viewportWidth, height: 945 })
    await openPlayer(page, seed, token)
    const title = page.getByRole('heading', { name: `${token}-player` })
    const tempo = page.getByText('66 BPM in 4/4')
    const panel = page.getByRole('group', { name: 'Audio controls' })
    const close = panel.getByRole('button', { name: 'Close' })
    const click = page.getByRole('button', { name: 'Start click' })
    const pad = page.getByRole('button', { name: 'Start pad' })

    for (const [toggle, dx, dy, name] of [
      [click, 0, -30, 'Click Mode'],
      [click, 0, 30, 'Click Volume'],
      [pad, 0, -30, 'Sound'],
      [pad, 0, 30, 'Pad Volume'],
      [pad, -30, 0, 'Brightness'],
      [pad, 30, 0, 'Attack'],
    ] as const) {
      await test.step(name, async () => {
        await expect(toggle).toBeVisible()
        const { x, y, width, height } = (await toggle.boundingBox())!
        await page.mouse.move(x + width / 2, y + height / 2)
        await page.mouse.down()
        await page.mouse.move(x + width / 2 + dx, y + height / 2 + dy)
        await page.mouse.up()

        await expect(panel.getByLabel(name, { exact: true })).toBeVisible()
        await expect(panel).toHaveCSS('border-top-width', '0px')
        await expect(panel.locator(':scope > div')).toHaveCSS('scrollbar-width', 'none')
        const left = (await title.boundingBox())!
        const right = (await tempo.boundingBox())!
        const row = (await panel.boundingBox())!
        expect(row.x).toBeGreaterThanOrEqual(left.x + left.width)
        expect(row.x + row.width).toBeLessThanOrEqual(right.x)
        expect(row.y).toBeLessThan(right.y + right.height)
        const controls = await panel.locator('button, input').evaluateAll((elements) =>
          elements.map((element) => {
            const { y, width, height } = element.getBoundingClientRect()
            return { centerY: y + height / 2, width, height }
          }),
        )
        expect(new Set(controls.map((control) => control.centerY)).size).toBe(1)
        if (name === 'Sound' || name === 'Click Mode') {
          await expect(close).toHaveCount(0)
          for (const control of controls) {
            expect(control.height).toBe(height)
            expect(control.width).toBeGreaterThanOrEqual(width)
          }
          // A scrolled edge can land on a fractional CSS pixel.
          await expect(panel.getByRole('button', { pressed: true })).toBeInViewport({ ratio: 0.99 })
        } else {
          await expect(close).toBeInViewport({ ratio: 1 })
          await expect(panel.locator('label > span').first()).toBeInViewport({ ratio: 1 })
        }
        if (name === 'Sound') {
          await expect(panel.getByText('Reverse piano')).toHaveCSS('white-space', 'nowrap')
          await panel.hover()
          await page.mouse.wheel(1000, 0)
          await expect(panel.getByText('Classic')).toBeInViewport()
        }
        if (name === 'Attack') {
          await panel.hover()
          await page.mouse.wheel(1000, 0)
          await expect(panel.getByLabel('Release')).toBeInViewport({ ratio: 1 })
        }

        if (name === 'Click Mode') await page.keyboard.press('Escape')
        else if (name === 'Sound') await title.click()
        else {
          await expect(close).toBeInViewport({ ratio: 1 })
          await close.click()
        }
        await expect(toggle).toBeVisible()
      })
    }
  })
}

// Flow: H1
test('H1: open player & navigate items', async ({ page, seed }) => {
  const token = uniqueToken('h1')
  await openPlayer(page, seed, token)
  await expect(page.getByText(`${token}-player`)).toBeVisible()
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('Home')
  await page.keyboard.press('End')
  await page.keyboard.press('Escape')
  await expect(page).toHaveURL(/\/collections/)
})

// Flow: H2
test('H2: chrome, TOC jump, filters', async ({ page, seed }) => {
  const token = uniqueToken('h2')
  await openPlayer(page, seed, token)
  await page.locator('body').click({ position: { x: 640, y: 400 } })
  await expect(page.getByText(/contents/i)).toBeVisible()
  const tocEntry = page.getByRole('button', { name: /verse/i }).first()
  if (await tocEntry.isVisible()) {
    await tocEntry.click()
  }
  await page.keyboard.press('m')
})

// Flow: H3 — logic covered in transpose-key.test.ts; e2e smoke for popover
test('H3: transpose current song', async ({ page, seed }) => {
  const token = uniqueToken('h3')
  await openPlayer(page, seed, token)
  await page.locator('body').click({ position: { x: 640, y: 400 } })
  const transposeBtn = page.getByRole('button', { name: /transpose/i })
  await expect(transposeBtn).toBeVisible()
  await transposeBtn.click()
  await page.getByTestId('capo-shape-G').click()
  await expect(page.getByText(/Key A.*Capo 2/)).toBeVisible()
  await transposeBtn.click()
  await page.getByTestId('transpose-key-D').click()
  await expect(page.getByText(/Key D.*Capo 7/)).toBeVisible()
  await page.keyboard.press('r')
})

// Flow: H4
test('H4: other sheet-mode keyboard controls', async ({ page, seed }) => {
  const token = uniqueToken('h4')
  await openPlayer(page, seed, token)
  await page.keyboard.press('s')
  await page.keyboard.press('n')
  await page.keyboard.press('l')
})
