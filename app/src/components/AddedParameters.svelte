<script lang="ts">
  import { tick } from 'svelte'
  import type { AddedParameter } from '../lib/api'
  import { type Key, t } from '../lib/i18n.svelte'
  import type { Requested } from '../lib/oauth'
  import { issuesAt } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import Button from './Button.svelte'
  import Issues from './Issues.svelte'
  import VariableField from './VariableField.svelte'

  type Props = { doc: OpenDocument; list: Requested; rows: Array<AddedParameter>; field: string; onchange: (rows: Array<AddedParameter>) => void }
  /** Paramètres ajoutés à une demande OAuth 2.0 : `audience`, `resource`, `prompt`… */
  let { doc, list, rows, field, onchange }: Props = $props()
  const ws = useWorkspace()
  const id = $props.id()
  let root: HTMLElement
  const { variables } = $derived(ws.contexts.of(doc.id))

  const PLACES: Array<{ id: NonNullable<AddedParameter['placement']>; label: Key }> = [{ id: 'body', label: 'ui.auth.in_body' }, { id: 'query', label: 'ui.auth.in_address' }, { id: 'header', label: 'ui.auth.in_header' }]
  /** Le navigateur n'envoie qu'une adresse : rien à choisir, sauf si le fichier demande autre chose, que le cœur refuserait. */
  const isBrowsed = $derived(list === 'authorizationRequest')
  const placesOf = ({ placement = 'header' }: AddedParameter) => (isBrowsed ? PLACES.filter((one) => one.id === 'query' || one.id === placement) : PLACES)

  const change = (i: number, part: AddedParameter) => onchange(rows.with(i, { ...rows[i], ...part }))
  const nameOf = (i: number) => String(rows[i]!.name ?? '') || t('ui.table.row', { position: i + 1 })
  async function add() {
    onchange([...rows, { name: '', value: '', placement: isBrowsed ? 'query' : 'body' }])
    await tick()
    root.querySelector<HTMLInputElement>('li:last-child input')?.focus()
  }
  function remove(i: number) {
    // Avant que la ligne parte avec son bouton.
    root.querySelector<HTMLElement>('[data-add]')?.focus()
    onchange(rows.toSpliced(i, 1))
  }
</script>

<dt id="{id}-list">{t(`ui.oauth.added.${list}`)}</dt>
<dd>
  <div bind:this={root} role="group" aria-labelledby="{id}-list">
    {#if rows.length}
      <ul>
        {#each rows as row, i (i)}
          <li>
            <span class="box"><VariableField label={t('ui.table.name_of', { position: i + 1 })} placeholder={t('ui.table.name')} {variables} value={String(row.name ?? '')} onchange={(name) => change(i, { name })} /></span>
            <span class="box"><VariableField label={t('ui.table.value_of', { name: nameOf(i) })} placeholder={t('ui.table.value')} {variables} value={String(row.value ?? '')} onchange={(value) => change(i, { value })} /></span>
            {#if !isBrowsed || row.placement !== 'query'}
              <select class="box" aria-label={t('ui.oauth.added_place', { name: nameOf(i) })} value={row.placement ?? 'header'} onchange={(event) => change(i, { placement: event.currentTarget.value as AddedParameter['placement'] })}>
                {#each placesOf(row) as { id, label } (id)}<option value={id}>{t(label)}</option>{/each}
              </select>
            {/if}
            <Button variant="icon" icon="close" label={t('ui.table.remove', { name: nameOf(i) })} onclick={() => remove(i)} />
          </li>
        {/each}
      </ul>
    {/if}
    <Issues issues={issuesAt(doc.issues, field)} place={field} />
    <Button icon="plus" data-add onclick={add}>{t('ui.params.add')}</Button>
  </div>
</dd>

<style>
  ul { display: grid; gap: var(--s3); margin-bottom: var(--s3); line-height: 1.4 }
  /* La valeur, une adresse souvent, garde de quoi se lire : la place du paramètre passe dessous. */
  li { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s2) }
  .box { flex: 1 1 110px; min-width: 0 }
  .box + .box { flex: 2 1 200px }
</style>
