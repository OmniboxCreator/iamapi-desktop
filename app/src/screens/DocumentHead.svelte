<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import RenameField from '../components/RenameField.svelte'
  import type { EnvironmentFile } from '../lib/api'
  import { environmentLook, paint } from '../lib/color'
  import { plural, t } from '../lib/i18n.svelte'
  import { openText, saveActive, selectEnvironment } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { duplicateItem, type ItemRef, renameItem, renameRefusal, trashEnvironment } from '../lib/state/items'
  import { isRequest } from '../lib/tree'

  /** Nom et fichier d'un dossier, de la collection ou d'un environnement : la place qu'occupe l'adresse d'une requête. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const collection = $derived(ws.collectionOf(doc))
  const isEnvironment = $derived(doc.kind === 'environment')
  const isActive = $derived(isEnvironment && collection?.environment === doc.path)
  const look = $derived(environmentLook({ name: doc.name, color: (doc.value as EnvironmentFile).color ?? null }, ws.scheme))
  const icon = $derived(isEnvironment ? look.icon : doc.kind === 'collection' ? 'collection' : 'folder')
  const item = $derived<ItemRef>({ collection: doc.collection ?? '', path: doc.path ?? '', name: doc.name })
  const file = $derived(doc.kind === 'collection' ? 'opencollection.yml' : doc.kind === 'folder' ? `${doc.path}/folder.yml` : doc.path)
  const count = $derived((ws.trees.get(doc.collection ?? '') ?? []).filter((node) => isRequest(node.kind) && (!doc.path || node.path.startsWith(`${doc.path}/`))).length)
  const isAbsent = $derived(doc.kind === 'folder' && doc.base === null)

  let isRenaming = $state(false)
  let pencil: HTMLButtonElement | undefined = $state()
  let head: HTMLElement
  /** Le crayon reprend le focus que tenait encore le champ ; un clic ailleurs l'a déjà donné à autre chose. */
  async function stop() {
    const isHere = head.contains(document.activeElement)
    isRenaming = false
    await tick()
    if (isHere) pencil?.focus()
  }
  /** Le nom change tout de suite, sur le disque : un brouillon ne le porte pas. */
  async function rename(name: string) {
    await renameItem(ws, item, name)
    await stop()
  }

  async function duplicate() {
    const path = await duplicateItem(ws, item)
    if (path !== null) await ws.open(item.collection, path, false)
  }
  function showActions(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.item.menu', { name: doc.name }),
      // Dupliquer et jeter un dossier se font dans l'arbre, où il est ; un environnement n'y figure pas.
      items: [
        { id: 'text', label: t('ui.text.open') },
        ...(isEnvironment ? [{ id: 'duplicate', label: t('ui.item.duplicate') }, { id: 'trash', label: t('ui.item.trash'), danger: true }] : []),
      ],
      pick: (id) => (id === 'text' ? openText(ws, doc) : id === 'duplicate' ? duplicate() : trashEnvironment(ws, item)),
    })
  }
</script>

<section bind:this={head} aria-label={t('ui.parent.head')} data-zone="address" {@attach isEnvironment ? paint(look) : undefined}>
  <div class="command">
    <span class={['plate', { colored: isEnvironment }]}><Icon name={icon} /></span>
    {#if isRenaming}
      <span class="field"><RenameField name={doc.name} label={t('ui.item.name')} onrename={rename} oncancel={stop} refuse={(name) => renameRefusal(ws, item, name)} /></span>
    {:else}
      <h2 title={doc.name}>{doc.name}</h2>
      <Button variant="icon" icon="edit" label={t('ui.item.rename_title', { name: doc.name })} bind:element={pencil} onclick={() => (isRenaming = true)} />
    {/if}
    <span class="push"></span>
    {#if isEnvironment}
      {#if isActive}<span class="active"><Icon name="check" />{t('ui.environment.active')}</span>{:else}<Button onclick={() => selectEnvironment(ws, doc.path)}>{t('ui.environment.use')}</Button>{/if}
    {/if}
    <Button variant="icon" icon="more" label={t('ui.item.menu', { name: doc.name })} aria-haspopup="menu" onclick={showActions} />
  </div>
  <div class="echo">
    <Icon name="arrow" />
    <span class="file mono" title={file}>{file}</span>
    {#if isAbsent}<span>{t('ui.parent.no_file')}</span>{/if}
    {#if !isEnvironment}<span class="reach">{count ? plural('ui.parent.reach', count) : t('ui.parent.reach_none')}</span>{/if}
    {#if doc.isModified}
      <span class="push"><Button variant="quiet" icon="save" shortcut="save" onclick={() => saveActive(ws)}>{t('ui.action.save')}</Button></span>
    {/if}
  </div>
</section>

<style>
  section { container-type: inline-size; flex: none; background: var(--bg3); border-bottom: 1px solid var(--edge) }
  .command { display: flex; align-items: center; gap: var(--s3); height: 40px; padding: 8px var(--s3) 0 }
  .plate { display: grid; place-items: center; flex: none; width: 32px; height: 32px; border-radius: var(--r2); background: var(--bg4); color: var(--text2) }
  .plate.colored { background: var(--env); color: var(--env-ink) }
  h2 { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--t4) }
  .field { position: relative; display: flex; flex: 0 1 420px; min-width: 0; height: 32px; font-size: var(--t4) }
  .active { display: flex; align-items: center; gap: 6px; padding: 0 var(--s3); color: var(--env-text); font-weight: 600 }
  .echo { display: flex; align-items: center; gap: var(--s4); height: 28px; padding: 0 var(--s3) 0 18px; color: var(--text2); font-size: var(--t2); white-space: nowrap }
  .echo > :global(svg) { color: var(--text3); margin-right: -6px }
  .echo > span:not(.push) { min-width: 0; overflow: hidden; text-overflow: ellipsis }
  .file { flex: 0 1 auto }
  .reach { flex: 0 1 auto; color: var(--text) }
  .push :global(button) { height: 24px }
  @container (max-width: 560px) { .echo :global(.push kbd) { display: none } }
</style>
