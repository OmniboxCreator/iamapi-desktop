<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import Issues from '../components/Issues.svelte'
  import { t } from '../lib/i18n.svelte'
  import { issuesAt, placeOf, readAt, writeList } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  /** Valeurs de la réponse à garder dans une variable, sans écrire de script : les `actions` du fichier. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  type Action = { type?: string; phase?: string; selector?: { expression?: string; method?: string }; variable?: { name?: string; scope?: string }; disabled?: boolean }
  const SCOPES = ['runtime', 'request', 'folder', 'collection', 'environment'] as const
  const field = $derived(placeOf(doc.kind, 'extract'))
  const rows = $derived((readAt(doc.value, field) ?? []) as Array<Action>)
  /** Ce que le cœur joue. Autre chose arrête l'envoi, et cet écran ne saurait pas l'écrire. */
  const isKnown = ({ type, phase, selector }: Action) => type === 'set-variable' && phase === 'after-response' && selector?.method === 'jsonq'
  let root: HTMLElement

  const save = (next: Array<Action>) => ws.documents.editValue(doc, (file) => writeList(file, field, next))
  const change = (i: number, part: Action) => save(rows.with(i, { ...rows[i], ...part }))
  async function add() {
    save([...rows, { type: 'set-variable', phase: 'after-response', selector: { expression: 'res.body.', method: 'jsonq' }, variable: { name: '', scope: 'runtime' } }])
    await tick()
    root.querySelector<HTMLInputElement>('.rule:last-of-type .expression')?.focus()
  }
  function remove(i: number) {
    // Avant que la ligne parte avec son bouton.
    root.querySelector<HTMLElement>('[data-add]')?.focus()
    save(rows.toSpliced(i, 1))
  }
</script>

<div class="scroll" bind:this={root}>
  <p>{t('ui.extract.rows_text')}</p>
  <Issues issues={issuesAt(doc.issues, field)} place={field} />
  {#each rows as row, i (i)}
    <div class="rule">
      <input type="checkbox" aria-label="{t('ui.scripts.enabled')} {i + 1}" checked={!row.disabled} onchange={(event) => change(i, { disabled: !event.currentTarget.checked || undefined })} />
      {#if isKnown(row)}
        <label class="box"><input class="mono expression" aria-label="{t('ui.scripts.expression')} {i + 1}" spellcheck="false" autocomplete="off" value={row.selector?.expression ?? ''} oninput={(event) => change(i, { selector: { ...row.selector, expression: event.currentTarget.value } })} /></label>
        <label class="box"><input class="mono" aria-label="{t('ui.extract.variable')} {i + 1}" placeholder={t('ui.extract.variable')} spellcheck="false" autocomplete="off" value={row.variable?.name ?? ''} oninput={(event) => change(i, { variable: { ...row.variable, name: event.currentTarget.value } })} /></label>
        <select class="box" aria-label="{t('ui.extract.scope')} {i + 1}" value={row.variable?.scope ?? ''} onchange={(event) => change(i, { variable: { ...row.variable, scope: event.currentTarget.value } })}>
          {#if !SCOPES.includes(row.variable?.scope as 'runtime')}<option value={row.variable?.scope ?? ''}>{row.variable?.scope ?? '—'}</option>{/if}
          {#each SCOPES as scope (scope)}<option value={scope}>{t(`ui.extract.scope.${scope}`)}</option>{/each}
        </select>
      {:else}
        <span class="other">{t('ui.extract.unknown')}</span>
      {/if}
      <Button variant="icon" icon="close" label={t('ui.table.remove', { name: row.variable?.name || i + 1 })} onclick={() => remove(i)} />
    </div>
  {/each}
  <Button icon="plus" data-add onclick={add}>{t('ui.extract.add')}</Button>
</div>

<style>
  .scroll { padding: 6px 12px 12px }
  p { margin-bottom: var(--s3); color: var(--text2); line-height: 1.4 }
  .rule { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s2); padding: 4px 0 }
  label { flex: 2 1 140px; min-width: 0 }
  label + label { flex: 1 1 100px }
  select { flex: none }
  .other { flex: 1; color: var(--text2) }
  .rule:last-of-type { margin-bottom: var(--s3) }
</style>
