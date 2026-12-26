<script lang="ts">
  import { closeSearchPanel, findNext, findPrevious, getSearchQuery, replaceAll, replaceNext, SearchQuery, setSearchQuery } from '@codemirror/search'
  import { type EditorView, runScopeHandlers, type ViewUpdate } from '@codemirror/view'
  import { untrack } from 'svelte'
  import { number, plural, t } from '../lib/i18n.svelte'
  import Button from './Button.svelte'

  let { view }: { view: EditorView } = $props()
  /** Au-delà, le compte s'arrête : il servirait moins qu'il ne coûterait à chaque frappe. */
  const LIMIT = 1000
  let query = $state.raw(untrack(() => getSearchQuery(view.state)))
  let isReplacing = $state(false)
  let place = $state.raw(untrack(() => count(view)))

  function count({ state }: EditorView) {
    const wanted = getSearchQuery(state)
    const { from, to } = state.selection.main
    let [index, total] = [0, 0]
    if (!wanted.valid) return { index, total }
    const matches = wanted.getCursor(state)
    for (let match = matches.next(); !match.done && total < LIMIT; match = matches.next()) {
      total++
      if (match.value.from === from && match.value.to === to) index = total
    }
    return { index, total }
  }

  /** Appelé par CodeMirror après chaque changement. */
  export function update(change: ViewUpdate) {
    const isNew = change.transactions.some((transaction) => transaction.effects.some((effect) => effect.is(setSearchQuery)))
    if (isNew) query = getSearchQuery(change.state)
    if (isNew || change.docChanged || change.selectionSet) place = count(change.view)
  }

  function commit(change: Partial<{ search: string; replace: string; caseSensitive: boolean; regexp: boolean; wholeWord: boolean }>) {
    const { search, replace, caseSensitive, regexp, wholeWord } = query
    view.dispatch({ effects: setSearchQuery.of(new SearchQuery({ search, replace, caseSensitive, regexp, wholeWord, ...change })) })
  }

  function onkeydown(event: KeyboardEvent) {
    const isReplaceField = (event.target as Element).matches('.with')
    if (event.key === 'Enter' && !event.ctrlKey) (isReplaceField ? replaceNext : event.shiftKey ? findPrevious : findNext)(view)
    else if (!runScopeHandlers(view, event, 'search-panel')) return
    event.preventDefault()
    event.stopPropagation()
  }
  // Entrée sur un bouton l'actionne ; Échap et F3 restent ceux de la recherche.
  const onbuttonkey = (event: KeyboardEvent) => {
    if (event.key === 'Enter' || !runScopeHandlers(view, event, 'search-panel')) return
    event.preventDefault()
    event.stopPropagation()
  }
  const OPTIONS = [
    ['caseSensitive', 'Aa', 'ui.search.case'],
    ['wholeWord', '[ab]', 'ui.search.word'],
    ['regexp', '.*', 'ui.search.regexp'],
  ] as const
</script>

<search>
  <div class="finder">
    <span class="box"><input type="text" {...{ 'main-field': 'true' }} value={query.search} aria-label={t('ui.search.find')} aria-invalid={(query.search !== '' && !query.valid) || undefined} placeholder={t('ui.search.find')} spellcheck="false" autocomplete="off" oninput={(event) => commit({ search: event.currentTarget.value })} {onkeydown} /></span>
    <span class="count" role="status">
      {#if place.total && !place.index}{plural('ui.count.results', place.total)}{:else if place.total}{t('ui.search.count', { index: number(place.index), total: number(place.total) + (place.total === LIMIT ? '+' : '') })}{:else if query.search}{t('ui.search.none')}{/if}
    </span>
    {#each OPTIONS as [option, sign, label] (option)}
      <Button variant="icon" label={t(label)} aria-pressed={query[option]} onclick={() => commit({ [option]: !query[option] })} onkeydown={onbuttonkey}><span class="sign mono" data-sign={sign}></span></Button>
    {/each}
    <Button variant="icon" icon="up" label={t('ui.search.previous')} shortcut="findPrevious" onclick={() => findPrevious(view)} onkeydown={onbuttonkey} />
    <Button variant="icon" icon="down" label={t('ui.search.next')} shortcut="findNext" onclick={() => findNext(view)} onkeydown={onbuttonkey} />
    <Button variant="icon" icon="edit" label={t('ui.search.replace')} aria-expanded={isReplacing} onclick={() => (isReplacing = !isReplacing)} onkeydown={onbuttonkey} />
    <Button variant="icon" icon="close" label={t('ui.action.close')} onclick={() => closeSearchPanel(view)} onkeydown={onbuttonkey} />
  </div>
  {#if isReplacing}
    <div class="finder">
      <span class="box"><input type="text" class="with" value={query.replace} aria-label={t('ui.search.replace_with')} placeholder={t('ui.search.replace_with')} spellcheck="false" autocomplete="off" oninput={(event) => commit({ replace: event.currentTarget.value })} {onkeydown} {@attach (node) => node.focus()} /></span>
      <Button variant="quiet" onclick={() => replaceNext(view)} onkeydown={onbuttonkey}>{t('ui.search.replace')}</Button>
      <Button variant="quiet" onclick={() => replaceAll(view)} onkeydown={onbuttonkey}>{t('ui.search.replace_all')}</Button>
    </div>
  {/if}
</search>

<style>
  search { font-family: var(--ui) }
  /* Un signe, pas un texte : le nom du bouton est son étiquette. */
  .sign::before { content: attr(data-sign); font-size: var(--t2); letter-spacing: -.03em }
</style>
