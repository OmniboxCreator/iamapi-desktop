<script lang="ts">
  import { untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Keys from '../components/Keys.svelte'
  import type { Collection, CollectionId, CopyAnswer } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { failureText, plural, t } from '../lib/i18n.svelte'
  import { scopeName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  /** À qui sont les secrets de cette collection : copie, déplacement, ou identité changée (docs/06, section 3). */
  const props: { id: CollectionId } = $props()
  const ws = useWorkspace()
  /** Lu une fois : une réponse reçue après la fermeture en a encore besoin. */
  const id = untrack(() => props.id)
  const collection = $derived(ws.collections.find((other) => other.id === id))
  const asked = $derived(collection?.state)
  let failure = $state('')
  /** Les boutons restent actifs : éteint, celui qui a le focus le perdrait. */
  let isAnswering = false

  /** Plus rien à demander : répondu ici, ou par une autre fenêtre. */
  const isSettled = $derived(asked?.type !== 'copied' && asked?.type !== 'renewed')
  $effect(() => {
    if (isSettled) ws.gate.answer('collection', true)
  })
  function later() {
    ws.postponed.add(id)
    ws.gate.answer('collection', false)
  }

  async function settle(answer: () => Promise<Collection>, said: string) {
    if (isAnswering) return
    isAnswering = true
    failure = ''
    try {
      const now = await answer()
      // Rust peut reposer la question : un autre dossier a répondu entre-temps. Elle se redessine alors.
      ws.collections = ws.collections.map((other) => (other.id === id ? now : other))
      if (now.state.type === 'ready') ws.dialogs.say(said)
    } catch (reason) {
      failure = failureText(failureOf(reason))
    } finally {
      isAnswering = false
    }
  }
  const identify = (answer: CopyAnswer, said: string) => settle(() => ws.api.collectionIdentify({ collection: id, answer }), said)
  const reclaim = (take: boolean, said: string) => settle(() => ws.api.collectionReclaim({ collection: id, take }), said)
</script>

{#snippet card(title: string, text: string, onclick: () => unknown, path?: string)}
  <button type="button" class="card" {onclick}>
    <b>{title}</b>
    {#if path}<span class="path mono">{path}</span>{/if}
    <span>{text}</span>
  </button>
{/snippet}

{#if collection && asked}
  <Dialog size="wide" alert title={t(asked.type === 'copied' ? 'ui.copy.title' : 'ui.reclaim.title', { name: collection.name })} icon={asked.type === 'copied' ? 'collection' : 'lock'} describedby={asked.type === 'copied' ? 'copy-text copy-places' : 'copy-text copy-this copy-count'} onclose={later}>
    {#if asked.type === 'copied'}
      <p id="copy-text">{t('ui.copy.text')}</p>
      <dl id="copy-places">
        <dt>{t('ui.copy.this')}</dt><dd class="mono">{collection.root}</dd>
        <dt>{t('ui.copy.known')}</dt><dd class="mono">{asked.original}<span class="fact">{asked.verified ? t('ui.copy.verified') : t('ui.copy.unverified')}</span></dd>
      </dl>
      <div class="cards" role="group" aria-label={t('ui.copy.answers')}>
        {@render card(t('ui.copy.share'), t('ui.copy.share_text'), () => identify({ type: 'share' }, t('ui.copy.shared')))}
        {@render card(t('ui.copy.copy'), t('ui.copy.copy_text'), () => identify({ type: 'copy' }, t('ui.copy.copied')))}
        {#each asked.verified ? [] : asked.candidates as path, from (path)}
          {@render card(t('ui.copy.moved'), t('ui.copy.moved_text'), () => identify({ type: 'moved', from }, t('ui.copy.followed')), path)}
        {/each}
      </div>
    {:else if asked.type === 'renewed'}
      <div id="copy-text"><p>{t('ui.reclaim.text')}</p><p>{t('ui.reclaim.who')}</p></div>
      <dl>
        <dt>{t('ui.copy.this')}</dt><dd class="mono" id="copy-this">{collection.root}</dd>
        <dt id="copy-count">{plural('ui.count.secrets', asked.secrets.length)}</dt>
        <dd class="secrets"><ul>{#each asked.secrets as secret (`${secret.scope} ${secret.name}`)}<li><span class="mono">{secret.name}</span> <span class="fact">{scopeName(secret.scope, collection.name)}</span></li>{/each}</ul></dd>
      </dl>
    {/if}
    {#if failure}<p class="bad" role="alert">{failure}</p>{/if}
    {#snippet footer()}
      <!-- « Plus tard » d'abord : Entrée, tapée sans lire, ne doit ouvrir aucun secret. -->
      <Button data-first onclick={later}>{t('ui.identity.later')}<Keys keys={['Escape']} /></Button>
      {#if asked.type === 'renewed'}
        <Button onclick={() => reclaim(false, t('ui.reclaim.left'))}>{t('ui.reclaim.leave')}</Button>
        <Button variant="strong" onclick={() => reclaim(true, t('ui.reclaim.taken'))}>{t('ui.reclaim.take')}</Button>
      {/if}
    {/snippet}
  </Dialog>
{/if}

<style>
  p, #copy-text { color: var(--text2) }
  #copy-text p + p { margin-top: 6px }
  dl { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 6px var(--s4); margin: var(--s4) 0; padding: 10px 12px; background: var(--bg2); border-left: 3px solid var(--env-line); font-size: var(--t2) }
  dt { color: var(--text3) }
  dd { overflow-wrap: anywhere; line-height: 1.5 }
  .fact { display: block; font-family: var(--ui); color: var(--text2) }
  .secrets ul { max-height: 160px; overflow: auto }
  .secrets li { display: flex; flex-wrap: wrap; column-gap: var(--s3) }
  .cards { display: grid; gap: var(--s3) }
  .card { display: grid; gap: 2px; padding: 9px 12px; white-space: normal; text-align: left; border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  .card:hover { background: var(--bg4) }
  .card span { color: var(--text2) }
  .card b { font-weight: 600 }
  .card .path { color: var(--text); font-size: var(--t2); overflow-wrap: anywhere }
  .bad { margin-top: var(--s4); color: var(--bad) }
</style>
