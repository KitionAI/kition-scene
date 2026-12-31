/**
 * What of a file an import left out, in the person's language: `file.import` answers it in parts
 * (`leftOut`, from `LeftOut::told` of crates/formats/exchange/src/left_out.rs), beside the English
 * sentence an agent reads (`warning`).
 */

/** A kind of thing left out: its first items, and how many more there are. */
export type LeftOutPart =
  | { kind: 'pictures'; items: { name: string; why: string }[]; more: number }
  | { kind: 'maps'; map: string; items: string[]; more: number }
  | { kind: 'materials' | 'wires' | 'wiresBesideFaces' | 'facesAndWires'; items: { object: string; shown: string | null; others: (string | null)[]; more: number }[]; more: number }
  | { kind: 'points'; items: { object: string; count: number }[]; more: number }
  | { kind: 'animation' | 'groups' | 'extensions'; items: string[]; more: number }

type Translate = (key: string, values?: Record<string, string | number>) => string

/** A sentence for each kind of thing left out. */
export function leftOutText(parts: LeftOutPart[], t: Translate): string {
  const listed = (items: string[], more: number, between = t('leftOutComma')) =>
    [...items, ...(more > 0 ? [t('leftOutMore', { count: more })] : [])].join(between)
  const material = (name: string | null) => name ?? t('leftOutNoMaterial')
  const sentence = (part: LeftOutPart): string => {
    switch (part.kind) {
      case 'pictures':
        return listed(part.items.map(({ name, why }) => t('leftOutPicture', { name, why: t(`leftOutWhy_${why}`) })), part.more)
      case 'maps':
        return t('leftOutMap', { map: t(`leftOutMap_${part.map}`), materials: listed(part.items, part.more) })
      case 'materials':
      case 'wires':
      case 'wiresBesideFaces':
      case 'facesAndWires':
        return listed(
          part.items.map(({ object, shown, others, more }) =>
            t('leftOutMaterial', { object, shown: material(shown), others: listed(others.map(material), more) }),
          ),
          part.more,
          t('leftOutSemicolon'),
        )
      case 'points':
        return listed(part.items.map(({ object, count }) => t('leftOutPoint', { object, count })), part.more)
      default:
        return listed(part.items, part.more)
    }
  }
  // The textures of every kind make one sentence.
  const kinds = [...new Set(parts.map((part) => part.kind))]
  const said = kinds.map((kind) => t(`leftOut_${kind}`, { items: parts.filter((part) => part.kind === kind).map(sentence).join(t('leftOutSemicolon')) }))
  return said.join(t('leftOutSpace'))
}
