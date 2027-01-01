<script lang="ts">
  import Button from '../components/Button.svelte'
  import Issues from '../components/Issues.svelte'
  import ScriptPermission from './ScriptPermission.svelte'
  import { t } from '../lib/i18n.svelte'
  import { issuesAt, placeOf, readAt, writeList } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  let add = $state<HTMLButtonElement>()
  type Rule = { expression?: string; operator?: string; value?: string; disabled?: boolean }
  const field = $derived(placeOf(doc.kind, 'tests'))
  const rows = $derived((readAt(doc.value, field) ?? []) as Array<Rule>)
  const operators = [
    'eq', 'neq', 'gt', 'gte', 'lt', 'lte', 'contains', 'notContains', 'startsWith', 'endsWith',
    'matches', 'notMatches', 'in', 'notIn', 'between', 'length', 'isNull', 'isEmpty', 'isNotEmpty',
    'isDefined', 'isUndefined', 'isTruthy', 'isFalsy', 'isNumber', 'isString', 'isBoolean', 'isArray', 'isJson',
  ]
  const isAlone = (operator = '') => operator.startsWith('is')
  /** Sans valeur attendue, l'ancienne quitte le fichier. Elle revient avec un opérateur qui en veut une, tant que l'onglet est ouvert. */
  function setOperator(index: number, operator: string) {
    const { value, ...row } = rows[index]!
    const place = `${doc.id} expected ${row.expression}`
    if (value != null) ws.kept.set(place, value)
    const next: Rule = { ...row, operator }
    save(rows.with(index, isAlone(operator) ? next : { ...next, value: value ?? (ws.kept.get(place) as string | undefined) ?? '' }))
  }

  const save = (next: Array<Rule>) => ws.documents.editValue(doc, file => writeList(file, field, next))
  const edit = (index: number, change: Rule) => save(rows.map((row, i) => i === index ? { ...row, ...change } : row))
</script>

<div class="tools">
  <Button bind:element={add} onclick={() => save([...rows, { expression: 'res.status', operator: 'eq', value: '200' }])}>{t('ui.scripts.add')}</Button>
</div>
<div class="scroll">
  <div class="issues"><Issues issues={issuesAt(doc.issues, field)} place={field} /></div>
  <ScriptPermission {doc} />
  {#each rows as row, i (i)}
    <div class="rule">
      <input type="checkbox" aria-label="{t('ui.scripts.enabled')} {i + 1}" checked={!row.disabled} onchange={event => edit(i, { disabled: !event.currentTarget.checked })} />
      <label class="box"><input aria-label="{t('ui.scripts.expression')} {i + 1}" value={row.expression ?? ''} oninput={event => edit(i, { expression: event.currentTarget.value })} /></label>
      <select class="box" aria-label="{t('ui.scripts.operator')} {i + 1}" value={row.operator ?? ''} onchange={event => { event.currentTarget.focus(); setOperator(i, event.currentTarget.value) }}>
        {#if !operators.includes(row.operator ?? '')}<option value={row.operator ?? ''}>{row.operator ?? '—'}</option>{/if}
        {#each operators as op (op)}<option value={op}>{op}</option>{/each}
      </select>
      <label class="box"><input aria-label="{t('ui.scripts.expected')} {i + 1}" disabled={isAlone(row.operator)} value={row.value ?? ''} oninput={event => edit(i, { value: event.currentTarget.value })} /></label>
      <Button label={t('ui.table.remove', { name: i + 1 })} onclick={() => { add?.focus(); save(rows.filter((_, n) => n !== i)) }}>×</Button>
    </div>
  {/each}
</div>

<style>
  .rule { display: flex; align-items: center; gap: var(--s2); padding: 4px 12px; min-width: 380px }
  label { flex: 1; min-width: 0 }
  input:disabled { opacity: .5 }
</style>
