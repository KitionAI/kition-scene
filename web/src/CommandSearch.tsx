import { useMemo, useRef, useState } from 'react'
import { Dialog, TextInput, useKitEditor, type KitCommand } from '@kition/base/editor'
import { SuggestionList } from '@kition/tessera/ui'

/** One thing the search finds: a command, where its menu row is, and its key. */
export type SearchEntry = { id: string; label: string; path: string; shortcut: string | null; run: () => void }

/** Commands a person reaches (a menu row or a key) and can run now, as search entries. */
export function searchEntries(commands: readonly KitCommand[], enabled: (id: string) => boolean, phrase: (english: string) => string, run: (id: string) => void): SearchEntry[] {
  return commands
    .filter((command) => (command.menu?.length || command.shortcut) && enabled(command.id))
    .map((command) => ({
      id: command.id,
      label: phrase(command.title),
      path: (command.menu ?? []).map((part) => phrase(part)).join(' ▸ '),
      shortcut: command.shortcut ?? null,
      run: () => run(command.id),
    }))
}

/** Whether `entry` matches every word of `query` (its name, its menu path or its id). */
function matches(entry: SearchEntry, query: string) {
  const text = `${entry.label} ${entry.path} ${entry.id}`.toLowerCase()
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => text.includes(word))
}

/**
 * F3's search: a field and the commands it finds in the current mode (name, menu path, key), in
 * Tessera's SuggestionList under the field: the keyboard stays in the field, Up and Down move the
 * lit row, Enter (or a click) runs it, Escape closes the dialog.
 */
export function CommandSearch({ entries, onClose }: { entries: SearchEntry[]; onClose: () => void }) {
  const { t } = useKitEditor()
  const field = useRef<HTMLInputElement>(null)
  const [query, setQuery] = useState('')
  const found = useMemo(() => entries.filter((entry) => matches(entry, query)).slice(0, 60), [entries, query])
  const choose = (id: string) => {
    const entry = found.find((item) => item.id === id)
    if (!entry) return
    onClose()
    entry.run()
  }
  return (
    <Dialog title={t('searchTitle')} testId="scene-search" onClose={onClose} actions={null}>
      <TextInput
        ref={field}
        className="scene-search-field"
        aria-label={t('searchTitle')}
        placeholder={t('searchPlaceholder')}
        value={query}
        autoFocus
        onChange={(event) => setQuery(event.target.value)}
        data-testid="scene-search-field"
      />
      <SuggestionList
        label={t('searchTitle')}
        className="scene-search-list"
        testId="scene-search-list"
        keysFrom={field}
        resetKey={query}
        rows={found.map((entry) => ({
          key: entry.id,
          label: entry.label,
          description: entry.path || undefined,
          shortcut: entry.shortcut ?? undefined,
          testId: 'scene-search-item',
          data: { id: entry.id },
        }))}
        onActivate={choose}
        empty={<p className="kui-muted scene-search-none">{t('searchNothing')}</p>}
      />
    </Dialog>
  )
}
