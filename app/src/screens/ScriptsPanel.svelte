<script lang="ts">
  import CodeEditor from '../components/CodeEditor.svelte'
  import Issues from '../components/Issues.svelte'
  import ScriptPermission from './ScriptPermission.svelte'
  import { t } from '../lib/i18n.svelte'
  import { issuesAt, placeOf, readAt, writeAt } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc, onposition }: { doc: OpenDocument; onposition: (line: number, column: number) => void } = $props()
  const ws = useWorkspace()
  const field = $derived(placeOf(doc.kind, 'scripts'))
  type Script = { type: string; code?: string; disabled?: boolean }
  const rows = $derived((readAt(doc.value, field) ?? []) as Array<Script>)
  const phases = $derived([
    { type: 'before-request', label: t('ui.scripts.before') },
    { type: 'after-response', label: t('ui.scripts.after') },
    { type: 'tests', label: t('ui.request.tests') },
  ])
  // Plusieurs scripts peuvent partager une phase. Leur position dans le fichier fixe leur ordre.
  const choices = $derived(phases.flatMap(({ type, label }) => {
    const indices = rows.flatMap((row, i) => row.type === type ? [i] : [])
    return (indices.length ? indices : [-1]).map((index, n) => ({
      type, index, id: type + n, label: indices.length > 1 ? label + ' ' + (n + 1) : label,
    }))
  }))
  let selected = $state('')
  const choice = $derived(choices.find(item => item.id === selected) ?? choices.find(item => item.index >= 0) ?? choices[0]!)
  const row = $derived(rows[choice.index])

  function update(change: { code?: string; disabled?: boolean }) {
    const next = rows.slice()
    if (!row) {
      selected = choice.id
      next.push({ type: choice.type, ...change })
    } else if (change.code === '' && Object.keys(row).every(key => key === 'type' || key === 'code') && rows.filter(item => item.type === row.type).length === 1) {
      selected = choice.id
      next.splice(choice.index, 1)
    } else next[choice.index] = { ...row, ...change }
    ws.documents.editValue(doc, file => writeAt(file, field, next.length ? next : undefined))
  }
</script>

<div class="tools">
  <select class="box" aria-label={t('ui.scripts.phase')} value={choice.id} onchange={event => selected = event.currentTarget.value}>
    {#each choices as item (item.id)}<option value={item.id}>{item.label}</option>{/each}
  </select>
  {#if row}
    <label><input type="checkbox" checked={!row.disabled} onchange={event => update({ disabled: !event.currentTarget.checked })} />{t('ui.scripts.enabled')}</label>
  {/if}
</div>
<div class="issues"><Issues issues={issuesAt(doc.issues, field)} place={field} /></div>
<ScriptPermission {doc} />
{#if rows.some(item => !phases.some(phase => phase.type === item.type))}
  <p>{t('ui.scripts.format')}</p>
{/if}
<div class="scroll">
  {#each [choice.id] as id (id)}
    <CodeEditor text={row?.code ?? ''} label={choice.label} language="text" variables={null} memory="{doc.id} script {id}" {onposition} onchange={code => update({ code })} />
  {/each}
</div>

<style>
  select { min-width: 0 }
  label { display: flex; align-items: center; gap: var(--s2) }
  p { padding: 6px 12px; color: var(--text2) }
</style>
