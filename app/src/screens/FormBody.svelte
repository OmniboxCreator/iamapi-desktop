<script module lang="ts">
  import { columnsWidth } from '../components/KeyValueTable.svelte'

  /** Sans les colonnes demandées. À côté d'elles, un chemin garde 200 px. */
  const least = (showTypes: boolean, showDescriptions: boolean) => (showTypes || showDescriptions ? 506 : 430)
  /** Largeur de volet où ce formulaire tient sans défiler. */
  export const formWidth = (showTypes: boolean, showDescriptions: boolean) => least(showTypes, showDescriptions) + columnsWidth(showTypes, showDescriptions)
</script>

<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import FilePath from '../components/FilePath.svelte'
  import FileTrouble from '../components/FileTrouble.svelte'
  import KeyValueTable from '../components/KeyValueTable.svelte'
  import type { Entry, MultipartField } from '../lib/api'
  import { foundAgain } from '../lib/entries'
  import { t } from '../lib/i18n.svelte'
  import { fileFailure } from '../lib/places'
  import { pickFiles, saidGone } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  type Props = {
    doc: OpenDocument
    rows: Array<MultipartField>
    /** Pointeur de la liste. */
    field: string
    showTypes: boolean
    showDescriptions: boolean
    onchange: (rows: Array<MultipartField>) => void
  }
  /** Formulaire multipart : chaque ligne porte un texte, ou un ou plusieurs fichiers. */
  let { doc, rows, field, showTypes, showDescriptions, onchange }: Props = $props()
  const ws = useWorkspace()
  let table: ReturnType<typeof KeyValueTable> | undefined = $state()
  let parts: HTMLElement | undefined = $state()
  export const add = () => table?.add()

  const isFile = (row: Entry) => (row as MultipartField).type === 'file'
  /** Un seul chemin s'écrit parfois sans liste. Sans fichier, une ligne vide où en choisir un. */
  const pathsOf = ({ value }: Entry): Array<string> => {
    const paths = [(value ?? []) as unknown].flat().map(String)
    return paths.length ? paths : ['']
  }
  const nameOf = (row: Entry, i: number) => String(row.name ?? '') || t('ui.table.row', { position: i + 1 })
  /** Un chemin vide désignerait le dossier de la collection. */
  const withPaths = (row: Entry, paths: Array<string>) => ({ ...row, value: paths.length > 1 ? paths : paths.filter(Boolean) }) as unknown as Entry

  async function pick(row: Entry, before: number, at: number) {
    const chosen = await pickFiles(ws, doc, true)
    if (!chosen.length) return
    // Les fichiers se relisent quand la fenêtre revient, donc à la fermeture du dialogue : une autre ligne a pu prendre ce rang.
    const i = foundAgain(rows as Array<Entry>, row, before)
    if (i < 0) return saidGone(ws)
    table?.replace(i, withPaths(row, pathsOf(row).toSpliced(at, 1, ...chosen)))
    await tick()
    parts?.querySelectorAll<HTMLElement>(`[data-row="${i}"] [data-cell=value] input`)[at]?.focus()
  }
  function toggle(row: Entry, i: number) {
    const next = isFile(row) ? { ...row, type: 'text', value: '' } : { ...row, type: 'file', value: [] }
    // Une valeur texte ne nomme pas un fichier, ni l'inverse : elle part, et se dit.
    const isLost = isFile(row) ? pathsOf(row).some(Boolean) : Boolean(row.value)
    table?.replace(i, next as unknown as Entry)
    if (isLost) ws.say('ui.body.kind_changed', { name: nameOf(row, i) })
  }
</script>

{#snippet files(row: Entry, i: number, onrow: (row: Entry) => void)}
  {const paths = $derived(pathsOf(row))}
  {#each paths as path, j (j)}
    {const label = $derived(t('ui.files.path_of', { position: j + 1, name: nameOf(row, i) }))}
    <FilePath {doc} value={path} {label} field="{field}/{i}/value/{j}" troubleId="file-trouble" isOff={row.disabled === true} onchange={(text) => onrow(withPaths(row, paths.with(j, text)))} onpick={() => pick(row, i, j)}>
      {#if paths.length > 1}<Button variant="icon" icon="close" label={t('ui.files.remove', { path: path || label })} onclick={() => onrow(withPaths(row, paths.toSpliced(j, 1)))} />{/if}
      {#if path && j === paths.length - 1}<Button variant="icon" icon="plus" label={t('ui.files.add_to', { name: nameOf(row, i) })} onclick={() => onrow(withPaths(row, [...paths, '']))} />{/if}
    </FilePath>
  {/each}
{/snippet}
{#snippet kind(row: Entry, i: number)}
  <span class={['kind', { on: isFile(row) }]}><Button variant="icon" icon="file" label={t('ui.body.file_field', { name: nameOf(row, i) })} aria-pressed={isFile(row)} onclick={() => toggle(row, i)} /></span>
{/snippet}

{#snippet trouble(i: number)}<FileTrouble {doc} field="{field}/{i}" id="file-trouble" />{/snippet}

<!-- Colonnes de plus dans un volet étroit : le tableau défile plutôt que d'écraser les chemins. -->
<div class={['parts', { sr: !rows.length }]} inert={!rows.length} bind:this={parts}>
  <KeyValueTable
    bind:this={table}
    {doc}
    label={t('ui.body.multipart')}
    rows={rows as Array<Entry>}
    {field}
    blank={{ type: 'text' }}
    least={least(showTypes, showDescriptions)}
    {showTypes}
    {showDescriptions}
    cell={{ isFor: isFile, content: files }}
    column={{ title: t('ui.body.file'), content: kind }}
    trouble={{ isIn: (i) => fileFailure(ws.contexts.of(doc.id).failure, `${field}/${i}`) !== null, content: trouble }}
    onchange={(next) => onchange(next as Array<MultipartField>)}
  />
</div>
{#if !rows.length}
  <div class="empty"><h2>{t('ui.body.no_field')}</h2><p>{t('ui.body.no_field_text')}</p></div>
{/if}

<style>
  .parts { overflow-x: auto }
  .parts :global(.issue td) { padding: 0 }
  /* Un chemin demande plus de place que le nom de son champ. */
  .parts :global(th:nth-child(2)) { width: 150px }
  @container (max-width: 520px) { .parts :global(th:nth-child(2)) { width: 112px } }
  .parts :global(.about) { width: 150px }
  .parts :global(.more) { width: 58px }
  /* Une ligne à plusieurs fichiers grandit vers le bas, son nom et ses outils restent en haut. */
  .parts :global(td) { vertical-align: top }
  .parts :global(td.more), .parts :global(td:last-child) { padding-top: 1px }
  .kind { display: inline-flex; vertical-align: middle }
  .kind:not(.on) :global(button) { color: var(--text3) }
</style>
