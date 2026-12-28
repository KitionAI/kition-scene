// The UI uses the person's selection and undo history. Agent calls have their own
// selection and command parameters. Resolve the frame again after every host open.
export function editor(page) {
  const kit = page.frameLocator('#kit')
  const run = (command, params = {}) => kit.locator('.kui-app').first().evaluate(
    (_, step) => window.kitScene.run([step]), { command, params },
  )
  const details = async () => (await page.evaluate(() => window.devHost.connection().ai.inspect({ origin: 'system' }))).details
  const select = name => kit.locator(`[data-testid="scene-outliner-item"][data-name="${name}"] .scene-outliner-name`).click()
  return { run, details, select }
}

// Match kit-editor's platform in the frame. WebKit can report Mac even on a Linux runner.
export async function editorShortcut(page, key) {
  const app = page.frameLocator('#kit').locator('.kui-app').first()
  const mac = await app.evaluate(() => /Mac|iPhone|iPad/i.test(navigator.platform))
  await app.press(`${mac ? 'Meta' : 'Control'}+${key}`)
}

// A bad parameter can also reject a command. Check the reason in the viewer.
export function refusal(page, command, params) {
  return page.evaluate(async step => {
    try {
      const result = await window.devHost.connection().ai.run([step], false)
      return result.error?.message ?? result.failed?.message ?? ''
    } catch (error) {
      return String(error?.message ?? error)
    }
  }, { command, params })
}
