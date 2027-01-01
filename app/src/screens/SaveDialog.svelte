<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Choices from '../components/Choices.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Keys from '../components/Keys.svelte'
  import NameField from '../components/NameField.svelte'
  import type { Collection } from '../lib/api'
  import { failureText, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { createCollection, nameless, openCollection } from '../lib/state/items'
  import { requestFile } from '../lib/state/workspace.svelte'
  import { parentOf, rowKey } from '../lib/tree'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()

  const folders = $derived(ws.rows.filter((row) => row.kind === 'collection' || row.kind === 'folder'))
  let chosen = $state(untrack(() => (doc.collection ? rowKey(doc.collection, doc.path ? parentOf(doc.path) : '') : '')))
  const place = $derived(folders.find((row) => row.key === chosen) ?? folders[0])
  /** Une requête jamais nommée prend la fin de son adresse, plus parlante que « Sans titre ». */
  let name = $state(untrack(() => (doc.path === null ? (String(requestFile(doc).http?.url ?? '').split(/[?#]/)[0]?.split('/').filter((part) => part && !part.includes('{{') && !part.includes(':')).at(-1) ?? doc.name) : doc.name)))
  let failure = $state('')
  /** Validée deux fois, la question créerait deux fichiers. Le bouton reste actif : éteint, il perdrait le focus. */
  let isSaving = false
  const close = () => (ws.savingAs = null)
  let where: HTMLElement

  /** La collection ouverte ou créée d'ici est celle où ranger : choisie, sous le clavier, Entrée enregistre. */
  async function choose(adding: Promise<Collection | null>) {
    const collection = await adding
    if (!collection) return
    chosen = rowKey(collection.id, '')
    await tick()
    where.querySelector<HTMLInputElement>('input:checked')?.focus()
  }

  async function submit() {
    if (!place || isSaving) return
    isSaving = true
    failure = ''
    await tick()
    failure = nameless(name)
    const reason = failure ? null : await ws.saveAs(doc, place.collection, place.path, name.trim())
    isSaving = false
    if (reason) failure = failureText(reason)
  }
</script>

<Dialog title={t('ui.save.title')} icon="save" onclose={close} onsubmit={submit}>
  <NameField id="save-name" label={t('ui.item.name')} bind:value={name} {failure} />
  <div class="where" bind:this={where}>
    {#if place}
      <Choices label={t('ui.save.where')} items={folders.map((row) => ({ id: row.key, label: row.name, icon: row.kind === 'collection' ? 'collection' : 'folder', level: row.level }))} value={place.key} onchange={(key) => (chosen = key)} />
    {:else}
      <p>{t('ui.save.no_collection')}</p>
    {/if}
    <div class="more">
      {#if !place}<Button icon="open" onclick={() => choose(openCollection(ws))}>{t('ui.collection.open')}</Button>{/if}
      <Button icon="plus" onclick={() => choose(createCollection(ws))}>{t('ui.collection.create')}</Button>
    </div>
  </div>
  {#snippet footer()}
    <Button onclick={close}>{t('ui.action.cancel')}<Keys keys={['Escape']} /></Button>
    <Button type="submit" variant="strong" disabled={!place}>{t('ui.action.save')}<Keys keys={['Enter']} /></Button>
  {/snippet}
</Dialog>

<style>
  .where { margin-top: var(--s4) }
  .where p { color: var(--text2); font-size: var(--t2) }
  .more { display: flex; flex-wrap: wrap; gap: var(--s3); margin-top: var(--s3) }
</style>
