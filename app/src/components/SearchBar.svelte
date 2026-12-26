<script lang="ts">
  import { untrack } from 'svelte'
  import type { Match, ResponseView } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { number, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import Button from './Button.svelte'

  /** `match` : résultat courant, avec la vue où il a été trouvé. */
  type Props = { view: ResponseView; match: { view: string; match: Match } | null; onclose: () => void }
  let { view, match = $bindable(), onclose }: Props = $props()
  const ws = useWorkspace()
  let query = $state('')
  /** Faux tant que la première réponse n'est pas arrivée : « Aucun résultat » serait prématuré. */
  let isSearched = $state(false)
  const found = $derived(match?.view === view.id ? match.match : null)
  let asked = 0
  /** Rang demandé en dernier : deux appuis rapides avancent de deux, sans attendre la première réponse. */
  let wanted = 0

  async function find(index: number) {
    const mine = ++asked
    wanted = index
    const { id } = view
    // Une réponse plus ancienne que la frappe, ou trouvée dans une autre vue, n'a plus de sens.
    const isLast = () => mine === asked && id === view.id
    const search = (): Promise<Match | null> =>
      ws.api.responseSearch({ view: id, query, index }).catch((reason) => {
        if (failureOf(reason).code !== 'ui.cancelled') throw reason
        // Arrêtée par une plus ancienne, arrivée après elle.
        return isLast() ? search() : null
      })
    const found = query ? await ws.attempt(search()) : null
    if (!isLast()) return
    isSearched = true
    match = found && { view: id, match: found }
    wanted = found?.index ?? 0
  }
  // Autre mise en forme : les rangées ne sont plus les mêmes.
  $effect(() => {
    void view.id
    untrack(() => {
      if (query) void find(wanted)
    })
  })
  const next = () => find(found ? wanted + 1 : 0)
  const previous = () => find(found ? wanted - 1 : 0)

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.ctrlKey) void (event.shiftKey ? previous() : next())
    else if (event.key === 'Escape') onclose()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  /** F3, où que soit le curseur : l'éditeur de la requête garde la sienne. */
  function onshortcut(event: KeyboardEvent) {
    if (event.defaultPrevented || event.key !== 'F3') return
    event.preventDefault()
    void (event.shiftKey ? previous() : next())
  }
  $effect(() => () =>
    untrack(() => {
      asked++
      match = null
    }),
  )
</script>

<svelte:window onkeydown={onshortcut} />

<search class="finder">
  <span class="box"><input type="text" bind:value={query} aria-label={t('ui.response.find')} placeholder={t('ui.response.find')} spellcheck="false" autocomplete="off" oninput={() => find(0)} {onkeydown} {@attach (node) => node.focus()} /></span>
  <span class="count" role="status">
    {#if found}{t('ui.search.count', { index: number(found.index + 1), total: number(found.total) + (found.capped ? '+' : '') })}{:else if query && isSearched}{t('ui.search.none')}{/if}
  </span>
  <Button variant="quiet" onclick={previous} shortcut="findPrevious">{t('ui.search.previous')}</Button>
  <Button variant="quiet" onclick={next} shortcut="findNext">{t('ui.search.next')}</Button>
  <Button variant="icon" icon="close" label={t('ui.action.close')} onclick={onclose} />
</search>

<style>
  @container (max-width: 520px) { search :global(.quiet kbd) { display: none } }
</style>
