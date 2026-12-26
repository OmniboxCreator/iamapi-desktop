<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import FilePath from '../components/FilePath.svelte'
  import FileTrouble from '../components/FileTrouble.svelte'
  import Icon from '../components/Icon.svelte'
  import Issues from '../components/Issues.svelte'
  import VariableField from '../components/VariableField.svelte'
  import type { FileEntry } from '../lib/api'
  import { foundAgain } from '../lib/entries'
  import { t } from '../lib/i18n.svelte'
  import { issuesAt } from '../lib/places'
  import { pickFiles, saidGone } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  type Props = {
    doc: OpenDocument
    entries: Array<FileEntry>
    /** Pointeur de la liste. */
    field: string
    onchange: (entries: Array<FileEntry>) => void
  }
  /** Fichier envoyé tel quel. Plusieurs peuvent être prêts, un seul part. */
  let { doc, entries, field, onchange }: Props = $props()
  const ws = useWorkspace()
  const group = $props.id()
  let list: HTMLElement | undefined = $state()
  /** Le cœur envoie le premier choisi. */
  const chosen = $derived(entries.findIndex((entry) => entry.selected === true))
  const nameOf = (i: number) => String(entries[i]?.filePath ?? '').split(/[\\/]/).at(-1) || t('ui.table.row', { position: i + 1 })

  const choose = (at: number, from = entries) => from.map((entry, i) => ({ ...entry, selected: i === at }))
  const change = (i: number, part: FileEntry) => onchange(entries.with(i, { ...entries[i], ...part }))

  /** Ajoute ces chemins ; le premier part, puisqu'on vient de le choisir. */
  export async function add(paths: Array<string>) {
    onchange(choose(entries.length, [...entries, ...paths.map((filePath) => ({ filePath, contentType: '' }))]))
    await tick()
    list?.querySelector<HTMLElement>(`[data-file="${entries.length - paths.length}"] input:not([type=radio])`)?.focus()
  }
  export async function pickMore() {
    const paths = await pickFiles(ws, doc, true)
    if (paths.length) await add(paths)
  }
  async function replace(i: number) {
    const before = entries[i]!
    const [filePath] = await pickFiles(ws, doc, false)
    if (filePath === undefined) return
    // Comme dans un formulaire : le fichier a pu être relu pendant le dialogue.
    const now = foundAgain(entries, before, i)
    if (now < 0) saidGone(ws)
    else change(now, { filePath })
  }
  async function remove(i: number) {
    const left = entries.toSpliced(i, 1)
    onchange(i === chosen ? choose(Math.min(i, left.length - 1), left) : left)
    await tick()
    const next = list?.querySelector<HTMLElement>(`[data-file="${Math.min(i, left.length - 1)}"] input`)
    ;(next ?? document.querySelector<HTMLElement>('#request-panel [data-add]'))?.focus()
  }
</script>

{#if entries.length}
  <table aria-label={t('ui.body.binary')}>
    <thead><tr><th><span class="sr">{t('ui.body.sent_file')}</span></th><th>{t('ui.body.file')}</th><th>{t('ui.body.content_type')}</th><th><span class="sr">{t('ui.table.tools')}</span></th></tr></thead>
    <tbody bind:this={list}>
      {#each entries as entry, i (i)}
        <tr data-file={i}>
          <td><label class="check"><input type="radio" name={group} checked={i === chosen} aria-label={t('ui.table.send', { name: nameOf(i) })} onchange={() => onchange(choose(i))} /></label></td>
          <td>
            <FilePath {doc} value={String(entry.filePath ?? '')} label={t('ui.files.path_label', { position: i + 1 })} field="{field}/{i}/filePath" troubleId="file-trouble" isOff={i !== chosen} onchange={(filePath) => change(i, { filePath })} onpick={() => replace(i)} />
            <FileTrouble {doc} field="{field}/{i}" id="file-trouble" />
            <Issues issues={issuesAt(doc.issues, `${field}/${i}`)} place="{field}/{i}" />
          </td>
          <td class="type"><VariableField value={String(entry.contentType ?? '')} label={t('ui.body.type_of', { name: nameOf(i) })} suggest="content-type" variables={ws.contexts.of(doc.id).variables} isOff={i !== chosen} placeholder="application/octet-stream" onchange={(contentType) => change(i, { contentType })} /></td>
          <td><Button variant="icon" icon="close" label={t('ui.table.remove', { name: nameOf(i) })} onclick={() => remove(i)} /></td>
        </tr>
      {/each}
    </tbody>
  </table>
  {#if chosen < 0}<p class="none warn"><Icon name="alert" /><span>{t('ui.body.none_sent')}</span></p>{/if}
{:else}
  <div class="empty">
    <h2>{t('ui.body.no_file')}</h2>
    <p>{t('ui.body.no_file_text')}</p>
    <p class="start"><Button icon="open" onclick={pickMore}>{t('ui.files.pick')}</Button><Button variant="quiet" onclick={() => add([''])}>{t('ui.files.type_path')}</Button></p>
  </div>
{/if}

<style>
  table { table-layout: fixed }
  td { height: 30px; padding: 0; vertical-align: top }
  tr:hover td { background: var(--bg3) }
  th:first-child { width: 38px }
  th:nth-child(3) { width: 34% }
  th:last-child { width: 36px }
  .check { display: flex; align-items: center; height: 29px; padding-left: 14px; cursor: pointer }
  input[type='radio'] { appearance: none; display: grid; place-items: center; width: 16px; height: 16px; border: 1px solid var(--edge-strong); border-radius: 50%; background: var(--bg2); cursor: pointer }
  input[type='radio']:checked { border-color: var(--text2) }
  input[type='radio']:checked::after { content: ''; width: 8px; height: 8px; border-radius: 50%; background: var(--text2) }
  input[type='radio']:focus-visible { outline-offset: 2px }
  .type { border-left: 1px solid var(--rule) }
  .type > :global(.field) { height: 29px }
  td:last-child { padding-top: 1px }
  td:last-child :global(button) { color: var(--text3) }
  .none { display: flex; gap: 6px; padding: 10px 14px }
  .start { display: flex; gap: var(--s3) }
  @media (forced-colors: active) { input[type='radio']:checked::after { background: Highlight; forced-color-adjust: none } }
</style>
