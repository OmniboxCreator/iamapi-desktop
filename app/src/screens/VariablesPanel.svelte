<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import KeyValueTable from '../components/KeyValueTable.svelte'
  import SecretValue from '../components/SecretValue.svelte'
  import VariableCell from '../components/VariableCell.svelte'
  import type { Entry, FileVariable } from '../lib/api'
  import { descriptionOf } from '../lib/entries'
  import { failureText, hasText, type Key, plural, t } from '../lib/i18n.svelte'
  import { placeOf, readAt, writeAt } from '../lib/places'
  import { keepScroll } from '../lib/scroll'
  import { targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { makePlain, makeSecret } from '../lib/state/environments'
  import { followLines, lineSpots } from '../lib/state/held.svelte'
  import { isPlain, typeOf, TYPES, withType } from '../lib/variables'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const field = $derived(placeOf(doc.kind, 'variables'))
  const own = $derived((readAt(doc.value, field) ?? []) as Array<FileVariable>)
  const spots = $derived(lineSpots(own))
  const { variables, unread } = $derived(ws.contexts.of(doc.id))
  /** Illisibles : le dire, plutôt que « aucune ». Un parent d'environnement en cause se dit déjà sous « Hérite de ». */
  const trouble = $derived(unread && !(doc.kind === 'environment' && unread.code.startsWith('run.environment_')) ? unread : null)
  /** Ses propres secrets ont leur ligne au-dessus ; ses autres valeurs se relisent ici remplies, pour une requête. */
  const others = $derived([...(variables?.values() ?? [])].filter((variable) => ['global', 'session'].includes(variable.origin.level) || variable.origin.path !== null || (doc.kind === 'request' && !variable.secret)))
  const title = $derived(doc.kind === 'request' ? t('ui.variables.all') : doc.kind === 'collection' ? t('ui.variables.stronger') : t('ui.variables.inherited'))
  let table: ReturnType<typeof KeyValueTable> | undefined = $state()
  let wantsDescriptions = $state<boolean | null>(null)
  const showDescriptions = $derived(wantsDescriptions ?? own.some((variable) => descriptionOf(variable as Entry) !== ''))

  function change(next: Array<Entry>, moves: ReadonlyArray<number>) {
    // Ce qui attend le coffre suit sa ligne ; ce qui y est, Rust le retrouve sous l'ancien nom, et le déplace à l'enregistrement.
    followLines(ws, doc.id, own, next as Array<FileVariable>, moves)
    const isRenaming = own.some((line, at) => line.secret && moves[at]! >= 0 && next[moves[at]!]!.name !== line.name)
    ws.documents.editValue(doc, (file) => writeAt(file, field, next))
    ws.contexts.schedule(doc, true)
    // Rust reconnaît chaque ligne d'un brouillon à l'autre : deux noms changés dans le même passeraient pour deux lignes déplacées.
    if (isRenaming) void ws.documents.flush(doc.id).catch(() => {})
  }
  /** Une valeur de chaque type : plus courte que son nom, elle laisse la place à la valeur. */
  const SAMPLES: Record<string, string> = { '': 'abc', string: 'abc', number: '123', boolean: 'true', object: '{ }', null: 'null' }
  const typeName = (type: string) => (!type || hasText(`ui.type.${type}`) ? t(`ui.type.${type || 'string'}` as Key) : type)
  function showTypes(event: MouseEvent, variable: FileVariable, i: number) {
    const type = typeOf(variable)
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.variables.type'),
      items: TYPES.map((id) => ({ id, label: typeName(id), checked: id === type || (!id && type === 'string') })),
      pick: (id) => table?.replace(i, withType(variable, id) as Entry),
    })
  }
  const toggle = (variable: FileVariable) => (variable.secret ? makePlain(ws, doc, variable) : makeSecret(ws, doc, variable))
</script>

{#snippet value(row: Entry, i: number, onchange: (row: Entry) => void)}
  <VariableCell {doc} variable={row as FileVariable} label={t('ui.table.value_of', { name: String(row.name ?? '') || t('ui.table.row', { position: i + 1 }) })} spot={spots[i]} onchange={(next) => onchange(next as Entry)} />
{/snippet}
{#snippet secret(row: Entry, i: number)}
  {const isSecret = $derived(Boolean((row as FileVariable).secret))}
  {const type = $derived(typeOf(row as FileVariable))}
  {const typeLabel = $derived(t('ui.variables.type_of', { name: String(row.name ?? '') || t('ui.table.row', { position: i + 1 }), type: typeName(type) }))}
  <span class="type mono"><Button variant="quiet" aria-haspopup="menu" title={typeLabel} onclick={(event) => showTypes(event, row as FileVariable, i)}><span class="sr">{typeLabel}</span>{SAMPLES[type] ?? type}</Button></span>
  <span class={['lock', { on: isSecret }]}>
    <Button variant="icon" icon={isSecret ? 'lock' : 'unlock'} label={t('ui.variables.secret_of', { name: String(row.name ?? '') || t('ui.table.row', { position: i + 1 }) })} aria-pressed={isSecret} onclick={() => toggle(row as FileVariable)} />
  </span>
{/snippet}

<div class="tools">
  <span>{variables ? plural('ui.count.variables', variables.size) : ''}</span>
  <span class="push"></span>
  {#if own.length}<Button variant="icon" icon="note" label={t('ui.table.describe')} aria-pressed={showDescriptions} onclick={() => (wantsDescriptions = !showDescriptions)} />{/if}
  <Button variant="quiet" icon="plus" data-add onclick={() => table?.add()}>{t('ui.variables.add')}</Button>
</div>
<div class="scroll" {@attach keepScroll(ws, `${doc.id} variables`)}>
  <!-- Toujours monté : « Ajouter » passe par lui. -->
  <div class={{ sr: !own.length }} inert={!own.length}>
    <KeyValueTable
      bind:this={table}
      {doc}
      label={t('ui.variables.own')}
      rows={own as Array<Entry>}
      {field}
      check={'ui.variables.enable'}
      suggest={{ name: 'none' }}
      {showDescriptions}
      cell={{ isFor: (row) => !isPlain(row as FileVariable), content: value }}
      column={{ title: t('ui.variables.type'), content: secret }}
      onchange={change}
    />
  </div>
  {#if trouble}
    <p class="unread bad"><Icon name="alert" /><span>{t('ui.variables.unreadable', { reason: failureText(trouble) })}</span></p>
  {/if}
  <!-- Tant qu'elles se lisent, une requête ne sait pas encore ce qu'elle voit. -->
  {#if !own.length && (doc.kind !== 'request' || (variables && !others.length && !trouble))}
    <div class="empty"><h2>{t('ui.variables.none')}</h2><p>{t('ui.variables.none_text')}</p></div>
  {/if}
  {#if others.length}
    {#if own.length || doc.kind !== 'request'}<h3>{title}</h3>{/if}
    <table class="reading" aria-label={title}>
      <thead><tr><th>{t('ui.table.name')}</th><th>{doc.kind === 'environment' ? t('ui.table.value') : t('ui.variables.value_in', { environment: ws.environmentName })}</th><th>{t('ui.variables.origin')}</th></tr></thead>
      <tbody>
        {#each others as variable (`${variable.origin.path} ${variable.name}`)}
          <tr>
            <td class="mono">{variable.name}</td>
            <td class="mono">{#if variable.secret}<SecretValue {doc} {variable} isBare />{:else}{variable.value}{/if}</td>
            <td>{targetName(ws, variable.origin)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>

<style>
  h3 { padding: var(--s5) 14px 4px; font-size: var(--t3) }
  .unread { display: flex; gap: 6px; padding: 10px 14px; line-height: 1.4 }
  .unread :global(svg) { margin-top: 1px }
  .type { display: inline-block; vertical-align: middle }
  .type :global(button) { display: block; width: 38px; height: 22px; padding: 0 2px; color: var(--text3); font-size: 10px; text-align: center; overflow: hidden; text-overflow: ellipsis }
  .lock { display: inline-flex; vertical-align: middle; color: var(--text3) }
  .lock:not(.on) :global(button) { color: inherit }
  .lock.on :global(button) { color: var(--text) }
</style>
