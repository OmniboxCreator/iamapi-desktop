// Réglages communs des éditeurs CodeMirror : couleurs de la maquette, variables, traductions.

import { HighlightStyle, indentUnit, syntaxHighlighting } from '@codemirror/language'
import { EditorState, type Extension, RangeSetBuilder, StateEffect } from '@codemirror/state'
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from '@codemirror/view'
import { tags } from '@lezer/highlight'
import type { Variable } from './api'
import { t } from './i18n.svelte'
import { placeholders } from './template'

/** Hauteur d'une ligne, `--line-height` : l'affichage par portions compte dessus. */
export const LINE_HEIGHT = 20

/** Nonce posé par Tauri sur la balise `<style>` d'index.html : CodeMirror crée ses styles sans 'unsafe-inline'. */
const cspNonce = () => EditorView.cspNonce.of(document.querySelector<HTMLStyleElement>('style#nonce')?.nonce ?? '')

const theme = EditorView.theme({
  '&': { height: '100%', color: 'var(--text)', backgroundColor: 'transparent' },
  '&.cm-focused': { outline: 'none' },
  '.cm-scroller': { font: 'var(--t3)/var(--line-height) var(--mono)', fontVariantLigatures: 'none' },
  '.cm-content': { padding: '6px 0 40px', caretColor: 'var(--text)' },
  '.cm-line': { padding: '0 16px 0 0' },
  '.cm-gutters': { background: 'var(--bg2)', color: 'var(--text3)', border: '0', paddingRight: '14px' },
  '.cm-lineNumbers .cm-gutterElement': { padding: '0 0 0 14px', minWidth: 'calc(3ch + 14px)' },
  '&.cm-focused .cm-activeLine, &.cm-focused .cm-activeLineGutter': { backgroundColor: 'var(--bg3)' },
  '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: 'transparent' },
  '.cm-cursor': { borderLeftColor: 'var(--text)' },
  '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': { background: 'var(--selection) !important' },
  ...Object.fromEntries(['key', 'string', 'number', 'word', 'punctuation'].map((kind) => [`.json-${kind}`, { color: `var(--${kind})` }])),
  // La couleur d'une variable passe avant celle du texte qui la contient.
  '.variable span': { color: 'inherit' },
  '.cm-guide': { boxShadow: 'inset 1px 0 0 var(--rule)' },
  '.cm-matchingBracket': { background: 'none' },
  '&.cm-focused .cm-matchingBracket': { background: 'var(--bg4)', outline: '1px solid var(--edge-strong)' },
  '.cm-faulty': { textDecoration: 'underline wavy var(--bad) 1.5px', textUnderlineOffset: '3px' },
  '.cm-faulty-number': { position: 'relative', color: 'var(--bad)', fontWeight: '700' },
  '.cm-faulty-number::before': { content: '""', position: 'absolute', left: '4px', top: '5px', border: '5px solid transparent', borderLeft: '6px solid var(--bad)', borderRight: '0' },
  '.cm-searchMatch': { backgroundColor: 'var(--env-tint)', outline: '1px solid var(--env-line)' },
  '.cm-searchMatch-selected': { backgroundColor: 'var(--selection)' },
  '.cm-panels': { background: 'var(--bg3)', color: 'var(--text)', borderBottom: '0' },
  '.cm-panels.cm-panels-top': { borderBottom: '0' },
})

const colors = syntaxHighlighting(
  HighlightStyle.define([
    { tag: tags.propertyName, color: 'var(--key)' },
    { tag: tags.string, color: 'var(--string)' },
    { tag: tags.number, color: 'var(--number)' },
    { tag: [tags.bool, tags.null], color: 'var(--word)' },
    { tag: [tags.punctuation, tags.separator, tags.bracket], color: 'var(--punctuation)' },
  ]),
)

/** Repère vertical de chaque niveau de retrait, à partir du deuxième. */
const guide = Decoration.mark({ class: 'cm-guide' })
function guides(view: EditorView): DecorationSet {
  const marks = new RangeSetBuilder<Decoration>()
  for (const { from, to } of view.visibleRanges) {
    for (let at = from; at <= to; ) {
      const line = view.state.doc.lineAt(at)
      const depth = Math.floor((line.text.length - line.text.trimStart().length) / 2)
      for (let i = 1; i < depth; i++) marks.add(line.from + i * 2, line.from + i * 2 + 2, guide)
      at = line.to + 1
    }
  }
  return marks.finish()
}

const decorated = (build: (view: EditorView) => DecorationSet, isDirty: (update: ViewUpdate) => boolean) =>
  ViewPlugin.fromClass(
    class {
      decorations: DecorationSet
      constructor(view: EditorView) {
        this.decorations = build(view)
      }
      update(update: ViewUpdate) {
        if (update.docChanged || update.viewportChanged || isDirty(update)) this.decorations = build(update.view)
      }
    },
    { decorations: (plugin) => plugin.decorations },
  )

const JSON_TOKEN = /("(?:[^"\\]|\\.)*"?)(\s*:)?|(-?\d[\d.eE+-]*)|(\b(?:true|false|null)\b)|[{}[\],:]+/g

/** Une chaîne JSON ne contient jamais de saut de ligne : un texte pris au milieu d'une réponse se colore juste. */
export function jsonTokens(text: string): Array<{ from: number; to: number; kind: string }> {
  return [...text.matchAll(JSON_TOKEN)].map(({ 0: all, 1: quoted, 2: colon, 3: number, 4: word, index: from }) => {
    const kind = quoted ? (colon ? 'key' : 'string') : number ? 'number' : word ? 'word' : 'punctuation'
    return { from, to: from + (quoted ?? all).length, kind }
  })
}

/**
 * Coloration JSON des seules lignes visibles. Les analyseurs de CodeMirror lisent en plus 100 Ko autour, par tranches de
 * 50 ms : un gros collage se sentait.
 * shortcut: au milieu d'une ligne de plus de 10 000 caractères, une chaîne coupée fausse les couleurs qui suivent ; à
 * reprendre depuis le début de la ligne si on les voit.
 */
const LONG_LINE = 10_000
export const jsonLines = decorated(
  (view) => {
    const marks = new RangeSetBuilder<Decoration>()
    for (const range of view.visibleRanges) {
      const { from: start } = view.state.doc.lineAt(range.from)
      const at = range.from - start < LONG_LINE ? start : range.from
      for (const { from, to, kind } of jsonTokens(view.state.sliceDoc(at, range.to))) {
        if (at + to > range.from) marks.add(at + from, at + to, Decoration.mark({ class: `json-${kind}` }))
      }
    }
    return marks.finish()
  },
  () => false,
)

/** À envoyer quand les variables ont changé : recolore sans toucher au texte. */
export const variablesChanged = StateEffect.define<null>()

/** Colore les `{{nom}}` d'après la table lue auprès de Rust. */
export function variableMarks(lookup: () => ReadonlyMap<string, Variable> | null): Extension {
  const build = (view: EditorView) => {
    const variables = lookup()
    const marks = new RangeSetBuilder<Decoration>()
    for (const { from, to } of view.visibleRanges) {
      for (const { start, end, name } of placeholders(view.state.sliceDoc(from, to))) {
        const isMissing = variables !== null && (variables.get(name)?.missing ?? true)
        marks.add(from + start, from + end, Decoration.mark({ class: isMissing ? 'variable missing' : 'variable', attributes: { 'data-variable': name } }))
      }
    }
    return marks.finish()
  }
  return decorated(build, (update) => update.transactions.some((tr) => tr.effects.some((effect) => effect.is(variablesChanged))))
}

/** Annonces de CodeMirror. */
const phrases = () =>
  EditorState.phrases.of({
    'current match': t('ui.search.current'),
    'on line': t('ui.search.on_line'),
    'replaced match on line $': t('ui.search.replaced_line'),
    'replaced $ matches': t('ui.search.replaced_many'),
    '$ unchanged lines': t('ui.conflict.unchanged'),
  })

export const common = (label: string): Extension => [
  theme,
  colors,
  cspNonce(),
  phrases(),
  indentUnit.of('  '),
  decorated(guides, () => false),
  EditorState.lineSeparator.of('\n'),
  EditorView.contentAttributes.of({ 'aria-label': label, spellcheck: 'false', tabindex: '0' }),
]

/** Plus petit remplacement qui mène de `before` à `after` : le curseur et les annulations survivent. */
export function difference(before: string, after: string): { from: number; to: number; insert: string } | null {
  if (before === after) return null
  let from = 0
  const shortest = Math.min(before.length, after.length)
  while (from < shortest && before[from] === after[from]) from++
  let tail = 0
  while (tail < shortest - from && before[before.length - 1 - tail] === after[after.length - 1 - tail]) tail++
  return { from, to: before.length - tail, insert: after.slice(from, after.length - tail) }
}
