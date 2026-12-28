// The editor in each display mode (kit-editor's EditorFrame: Menus and Classic), through the
// development host: node tests/modes.mjs [chromium|webkit]
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { runModeSmoke } from '@kition/base/dev-host/mode-smoke'

await runModeSmoke({
  kit: 'kit.scene',
  config: new URL('../vite.config.ts', import.meta.url).pathname,
  browser: process.argv[2] === 'webkit' ? webkit : chromium,
  createServer,
})
