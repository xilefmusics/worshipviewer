import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import sharp from 'sharp'

const appRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const iconsDir = join(appRoot, 'src-tauri', 'icons')
const sourcePath = join(iconsDir, 'icon-macos-source.png')
const outputPath = join(iconsDir, 'icon.icns')
const tauriCliPath = join(appRoot, 'node_modules', '@tauri-apps', 'cli', 'tauri.js')
const insetScale = 0.8

const sourceMetadata = await sharp(sourcePath).metadata()
if (sourceMetadata.width !== sourceMetadata.height || sourceMetadata.width !== 1024) {
  throw new Error('The macOS source icon must be a 1024 x 1024 PNG.')
}

const tempRoot = mkdtempSync(join(tmpdir(), 'worshipviewer-macos-icon-'))
const generatedIconsDir = join(tempRoot, 'icons')
const paddedSourcePath = join(tempRoot, 'icon-macos-padded.png')
mkdirSync(generatedIconsDir)

try {
  const contentSize = Math.round(sourceMetadata.width * insetScale)
  const leadingPadding = Math.floor((sourceMetadata.width - contentSize) / 2)
  const trailingPadding = sourceMetadata.width - contentSize - leadingPadding

  await sharp(sourcePath)
    .resize(contentSize, contentSize)
    .extend({
      top: leadingPadding,
      bottom: trailingPadding,
      left: leadingPadding,
      right: trailingPadding,
      background: { r: 0, g: 0, b: 0, alpha: 0 },
    })
    .png()
    .toFile(paddedSourcePath)

  execFileSync(
    process.execPath,
    [tauriCliPath, 'icon', paddedSourcePath, '--output', generatedIconsDir],
    { cwd: appRoot, stdio: 'inherit' },
  )
  copyFileSync(join(generatedIconsDir, 'icon.icns'), outputPath)
} finally {
  rmSync(tempRoot, { recursive: true, force: true })
}

console.log(`Generated ${outputPath} with ${Math.round(insetScale * 100)}% macOS icon scale.`)
