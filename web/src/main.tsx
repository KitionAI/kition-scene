import { createRoot } from 'react-dom/client'
import { connectHost, createKitStrings, withPhrases } from '@kition/base/editor'
import '@kition/base/editor/styles.css'
import './app.css'
import { App } from './App'
import { CATALOGS, PHRASES } from './strings'
import manifest from '../../kit.json'
import './commandIcons'

const root = createRoot(document.getElementById('root')!)

// Opened outside a host, the page says where it belongs instead of waiting forever.
const alone = window.setTimeout(() => {
  const t = createKitStrings(CATALOGS, navigator.language)
  root.render(<div className="kui-alone">{t('noHost')}</div>)
}, 3000)

// The manifest's `exports` give the frame its export button, File > Export… and the export dialog
// (KitCommon CM-F); the engine answers the file's bytes in base64.
void connectHost({
  id: manifest.id,
  version: manifest.version,
  capabilities: ['ai', 'kdm-state', 'checkpoints', 'view-state', 'presence', 'lease', 'history-authors'],
  brand: manifest.ui.brand,
  display: manifest.ui.display as 'menus',
  exports: manifest.exports,
  // The kit's agent section: the editor refuses an agent's step in a form kept for the person.
  agent: manifest.agent,
}).then((host) => {
  window.clearTimeout(alone)
  // The kit's own Chinese names for the engine's English labels.
  const phrase = withPhrases((english) => english, PHRASES, host.init.locale)
  // No StrictMode: its doubled effects would open the document twice, in two engine workers.
  root.render(<App host={host} phrase={phrase} />)
})
