<script lang="ts">
  import { onDestroy } from 'svelte'
  import Icon from '../components/Icon.svelte'
  import Issues from '../components/Issues.svelte'
  import type { FileText } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { issuesAt, readAt, TAGS, writeList } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  /** Étiquettes d'une requête ou d'un dossier : elles choisissent ce que joue une exécution en série. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  let input: HTMLInputElement | undefined = $state()
  let text = $state('')
  const issues = $derived(issuesAt(doc.issues, TAGS))
  const written = $derived(readAt(doc.value, TAGS))
  /** `null` : ce n'est pas une liste de textes. La modifier d'ici la perdrait. */
  const tags = $derived(written === undefined || written === null ? [] : Array.isArray(written) && written.every((tag) => typeof tag !== 'object') ? (written as Array<FileText>) : null)

  // Les autres gardent leur écriture : `2` reste un nombre dans le fichier.
  const save = (next: Array<FileText>) => ws.documents.editValue(doc, (file) => writeList(file, TAGS, next))
  /** Une virgule sépare : c'est ainsi que la commande les reçoit. */
  function add() {
    // Son onglet se ferme : ce document ne se modifie plus.
    if (!text.trim() || !tags || !ws.tabs.has(doc.id)) return
    const names = [...new Set(text.split(',').map((name) => name.trim()).filter(Boolean))]
    const fresh = names.filter((name) => !tags.some((tag) => String(tag) === name))
    text = ''
    if (fresh.length) save([...tags, ...fresh])
  }
  // WebKitGTK n'émet pas `blur` pour un champ qui quitte la page avec le focus.
  onDestroy(add)
  function remove(index: number) {
    save(tags!.toSpliced(index, 1))
    input?.focus()
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.isComposing) return
    // Enregistrer ou lancer prend aussi ce qui vient d'être tapé.
    if (event.ctrlKey) return void (['s', 'Enter'].includes(event.key) && add())
    if (event.key === 'Enter') add()
    else if (event.key === 'Backspace' && !text && tags!.length) remove(tags!.length - 1)
    else return
    event.preventDefault()
  }
</script>

<dt><label for="tags">{t('ui.tags.title')}</label></dt>
<dd>
  {#if tags}
    <div class="box">
      {#each tags as tag, i (i)}
        <span class="tag"><span class="name" title={String(tag)}>{tag}</span><button type="button" aria-label={t('ui.tags.remove', { name: String(tag) })} onclick={() => remove(i)}><Icon name="close" small /></button></span>
      {/each}
      <input id="tags" bind:this={input} bind:value={text} autocomplete="off" placeholder={t('ui.tags.add')} aria-describedby="tags-note" {onkeydown} oninput={() => text.includes(',') && add()} onblur={add} />
    </div>
  {/if}
  <p class="note" id="tags-note">{t(doc.kind === 'folder' ? 'ui.tags.for_folder' : 'ui.tags.for_request')}</p>
  <Issues {issues} place={TAGS} />
</dd>

<style>
  .box { flex-wrap: wrap; height: auto; min-height: 30px; gap: 4px; padding: 2px 4px }
  .tag { display: flex; align-items: center; min-width: 0; height: 24px; padding-left: 8px; border: 1px solid var(--edge); border-radius: var(--r1); background: var(--bg3) }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .tag button { display: grid; place-items: center; flex: none; width: 22px; height: 22px; color: var(--text3) }
  .tag button:hover { color: var(--text) }
  .box input { flex: 1 1 140px; height: 24px; padding: 0 6px }
</style>
