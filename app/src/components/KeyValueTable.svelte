<script module lang="ts">
  /** Place que prennent ces deux colonnes, en plus du reste du tableau. */
  export const columnsWidth = (showTypes: boolean, showDescriptions: boolean) => (showTypes ? 136 : 0) + (showDescriptions ? 160 : 0)
</script>

<script lang="ts" generics="Row extends Entry">
  import { onDestroy, type Snippet, tick, untrack } from 'svelte'
  import type { Entry } from '../lib/api'
  import { describe, descriptionOf, moved, parsePasted, rekeyed, spotOf } from '../lib/entries'
  import { isText } from '../lib/focus'
  import { issuesAt } from '../lib/places'
  import { type Key, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { History } from '../lib/state/history'
  import Button from './Button.svelte'
  import Icon from './Icon.svelte'
  import Issues from './Issues.svelte'
  import SecretField from './SecretField.svelte'
  import VariableField from './VariableField.svelte'

  type Props = {
    doc: OpenDocument
    label: string
    rows: Array<Row>
    /** `moves` : nouveau rang de chaque ligne d'avant, `-1` si elle est retirée. */
    onchange: (rows: Array<Row>, moves: ReadonlyArray<number>) => void
    /** Pointeur de la liste dans le document. Vide : ces lignes ne sont pas, une à une, celles du fichier. */
    field: string
    /** Cette valeur est un secret : elle ne se saisit pas en clair. */
    isSensitive?: (row: Row) => boolean
    /** Lignes du document à cet instant, même une fois le tableau quitté : un secret peut encore y revenir du coffre. */
    latest?: () => Array<Row>
    /** Lignes dont le nom vient d'ailleurs : ni nom à changer, ni retrait, ni ordre. */
    isFixed?: (row: Row) => boolean
    showDescriptions: boolean
    /** Colonne « Type de contenu », pour les parties d'un formulaire de fichiers. */
    showTypes?: boolean
    /** Textes courants à proposer, voir `VariableField`. */
    suggest?: { name?: string; value?: (row: Row) => string }
    /** Champs d'une ligne ajoutée ou collée, en plus de son nom et de sa valeur. */
    blank?: Partial<Row>
    /** Ce que fait la case d'une ligne. */
    check?: Key
    /** Valeur qui ne se tape pas dans un simple champ : la cellule écrit la ligne entière. */
    cell?: { isFor: (row: Row) => boolean; content: Snippet<[row: Row, i: number, onchange: (row: Row) => void]> }
    /** Colonne de plus, avant les outils. */
    column?: { title: string; content: Snippet<[row: Row, i: number]> }
    /** Ce qui ne va pas dans une ligne, au-delà de sa lecture : sur toute la largeur, sous elle. */
    trouble?: { isIn: (i: number) => boolean; content: Snippet<[i: number]> }
    /** Largeur sous laquelle le tableau défile, sans ses colonnes « Type de contenu » et « Description ». */
    least?: number
  }
  let { doc, label, rows, onchange, field, isSensitive = () => false, latest = () => [], isFixed = () => false, showDescriptions, showTypes = false, suggest = {}, blank = {}, check = 'ui.table.send', cell, column, trouble, least }: Props = $props()
  type Column = 'name' | 'value' | 'tools'
  const ws = useWorkspace()
  const variables = $derived(ws.contexts.of(doc.id).variables)
  let body: HTMLElement
  const id = $props.id()
  /** De quoi lire une valeur de 190 px à côté des colonnes que l'on demande, de 140 px sans elles : en dessous, le volet défile. */
  const isWide = $derived(showTypes || showDescriptions)
  const width = $derived((least ?? (column ? (isWide ? 515 : 430) : isWide ? 458 : 0)) + columnsWidth(showTypes, showDescriptions))
  let dragged = $state<number | null>(null)
  let isMounted = true
  onDestroy(() => (isMounted = false))

  // Une clé stable par ligne : sans elle, déplacer ou retirer une ligne mélangerait les champs en cours de saisie.
  let nextKey = 0
  let keys = $state.raw<Array<number>>(untrack(() => rows.map(() => nextKey++)))
  /** Lignes que désignent ces clés. */
  let known = untrack(() => rows)
  // Une ligne venue de l'adresse ou du disque reçoit la sienne avant d'être dessinée. Donnée à la première frappe, elle
  // ferait recréer le champ, et le reste de la frappe se perdrait.
  $effect.pre(() => {
    if (rows !== known) keys = rekeyed(known, untrack(() => keys), rows, () => nextKey++)
    known = rows
  })
  const keyed = $derived(rows.map((row, i) => ({ row, i, key: keys[i] ?? `+${i}` })))

  // Le navigateur n'annule que la dernière frappe, où qu'elle soit : le tableau annule lui-même ce qu'il change.
  const history = new History<{ rows: Array<Row>; keys: Array<number> }>(({ rows }) => JSON.stringify(rows))

  /** `cell` : frappes d'une même case, annulées ensemble. */
  function apply(next: Array<Row>, nextKeys = keys, cell = '') {
    const after = { rows: next, keys: next.map((_, i) => nextKeys[i] ?? nextKey++) }
    history.record({ rows, keys }, after, cell)
    write(after)
  }
  function write(next: { rows: Array<Row>; keys: Array<number> }) {
    // D'après les clés : tout document rendu par Rust remplace les objets des lignes, et les annulations gardent les anciens.
    const places = new Map(next.rows.map((_, i) => [next.keys[i], i]))
    const moves = rows.map((_, i) => places.get(keys[i]) ?? -1)
    ;[keys, known] = [next.keys, next.rows]
    onchange(next.rows, moves)
  }
  const put = (i: number, row: Row, cell = '') => apply(rows.with(i, row), keys, cell && `${keys[i]} ${cell}`)
  const change = (i: number, part: Partial<Entry>, cell = '') => put(i, { ...rows[i]!, ...part }, cell)

  async function focusCell(row: number, column: Column) {
    await tick()
    body.querySelector<HTMLElement>(`[data-row="${row}"] [data-cell=${column}] :is(input, button)`)?.focus()
  }

  /** Ajoute une ligne vide et y place le curseur. */
  export function add() {
    const at = rows.length
    apply([...rows, { ...blank, name: '', value: '' } as Row])
    void focusCell(at, 'name')
  }

  /** Remplace une ligne entière, annulable comme une frappe. */
  export const replace = (i: number, row: Row) => put(i, row)

  async function remove(i: number) {
    const last = rows.length - 2
    const name = nameOf(i)
    apply(rows.toSpliced(i, 1), keys.toSpliced(i, 1))
    ws.say('ui.table.removed', { name })
    if (last >= 0) return focusCell(Math.min(i, last), 'name')
    await tick()
    panel()?.querySelector<HTMLElement>('[data-add]')?.focus()
  }

  function move(from: number, to: number, column: Column = 'tools') {
    const total = rows.length
    if (to < 0 || to >= total || isFixed(rows[to]!)) return
    apply(moved(rows, from, to), moved(keys, from, to))
    ws.dialogs.announce(t('ui.table.moved', { position: to + 1, total }))
    void focusCell(to, column)
  }

  function paste(event: ClipboardEvent, i: number) {
    const pasted = parsePasted(event.clipboardData?.getData('text/plain') ?? '')
    if (!pasted) return
    event.preventDefault()
    const { name, value } = rows[i]!
    const isEmpty = !name && !value
    apply(rows.toSpliced(isEmpty ? i : i + 1, isEmpty ? 1 : 0, ...pasted.map((row) => ({ ...blank, ...row }) as Row)), keys.toSpliced(isEmpty ? i : i + 1, isEmpty ? 1 : 0, ...pasted.map(() => nextKey++)))
    ws.say('ui.table.pasted', { count: pasted.length })
  }

  /** La ligne d'un secret rangé au coffre a pu bouger ou disparaître pendant l'attente. */
  function place(key: number | string, spot: string, reference: string): boolean {
    const now = isMounted ? rows : latest()
    const i = isMounted ? keyed.findIndex((line) => line.key === key) : now.findIndex((_, i) => secretSpot(now, i) === spot)
    // Un fichier relu pendant l'attente a pu mettre une autre ligne à ce rang.
    if (i < 0 || !isSensitive(now[i]!)) return false
    if (isMounted) {
      change(i, { value: reference })
      // Les états d'avant portent peut-être la valeur, collée en clair : elle n'a plus à revenir.
      history.clear()
    }
    else onchange(now.with(i, { ...now[i]!, value: reference }), now.map((_, i) => i))
    return true
  }
  const secretSpot = (list: Array<Row>, i: number) => `${field} ${spotOf(list, i)}`
  function isWanted(key: number | string, spot: string): boolean {
    if (isMounted) return keyed.some((line) => line.key === key && isSensitive(line.row))
    const now = latest()
    return now.some((row, i) => isSensitive(row) && secretSpot(now, i) === spot)
  }

  /** Une case illisible (`disabled: oui`) compte comme active : c'est ainsi que le cœur l'enverrait. */
  const isOff = (row: Row) => row.disabled === true
  const columns = $derived(4 + Number(showTypes) + Number(showDescriptions) + Number(Boolean(column)))
  /** Problèmes de cette ligne, et ceux que porte chacune de ses cases : elle les cite, et se dit fautive. */
  const issuesIn = (i: number, part = '') => (field ? issuesAt(doc.issues, `${field}/${i}${part && `/${part}`}`) : [])
  const marks = (i: number, part: string) => (issuesIn(i, part).length ? { invalid: true, describedby: `${id}-${i}` } : {})
  const nameOf = (i: number) => String(rows[i]!.name ?? '') || t('ui.table.row', { position: i + 1 })

  function openMenu(i: number, anchor: HTMLElement) {
    const canMove = (to: number) => to >= 0 && to < rows.length && !isFixed(rows[to]!)
    ws.popups.open({
      anchor,
      label: t('ui.table.menu', { name: nameOf(i) }),
      items: [
        ...(canMove(i - 1) ? [{ id: 'up', label: t('ui.table.up'), keys: ['Alt', '↑'] }] : []),
        ...(canMove(i + 1) ? [{ id: 'down', label: t('ui.table.down'), keys: ['Alt', '↓'] }] : []),
        { id: 'remove', label: t('ui.table.remove_column'), danger: true },
      ],
      pick: (id) => (id === 'remove' ? remove(i) : move(i, id === 'up' ? i - 1 : i + 1)),
    })
  }

  function onkeydown(event: KeyboardEvent, i: number) {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key]
    if (!event.altKey || event.ctrlKey || !step) return
    event.preventDefault()
    const cell = (event.target as HTMLElement).closest<HTMLElement>('[data-cell]')?.dataset.cell
    move(i, i + step, cell === 'name' || cell === 'value' ? cell : 'tools')
  }

  const panel = () => body.closest('[role=tabpanel]')
  /** Dans le tableau, ou sur un bouton de son volet : retirer la dernière ligne y mène. */
  function onundo(event: KeyboardEvent) {
    const isUndo = event.ctrlKey && !event.altKey && ['z', 'y'].includes(event.key.toLowerCase())
    const target = event.target as HTMLElement
    const isHere = body.contains(target) ? (target as HTMLInputElement).type !== 'password' : !isText(target) && panel()?.contains(target)
    if (!isUndo || !isHere || event.defaultPrevented) return
    event.preventDefault()
    const isRedo = event.shiftKey || event.key.toLowerCase() === 'y'
    const next = isRedo ? history.redo({ rows, keys }) : history.undo({ rows, keys })
    if (!next) return
    const at = next.keys.findIndex((key, i) => key !== keys[i])
    write(next)
    if (at >= 0) void focusCell(at, 'name')
  }
</script>

<svelte:window onkeydown={onundo} />

<table aria-label={label} class={{ packed: columns > 4, extended: column }} style:min-width="{width}px">
  <thead>
    <tr>
      <th><span class="sr">{t('ui.table.active')}</span></th>
      <th>{t('ui.table.name')}</th>
      <th>{t('ui.table.value')}</th>
      {#if showTypes}<th class="types">{t('ui.body.content_type')}</th>{/if}
      {#if showDescriptions}<th class="about">{t('ui.table.description')}</th>{/if}
      {#if column}<th class="more">{column.title}</th>{/if}
      <th><span class="sr">{t('ui.table.tools')}</span></th>
    </tr>
  </thead>
  <!-- Un champ qui prend le focus sous les gestes vient à côté d'eux. -->
  <tbody bind:this={body} onfocusin={({ target }) => (target as HTMLElement).scrollIntoView({ block: 'nearest', inline: 'nearest' })}>
    {#each keyed as { row, i, key } (key)}
      {const name = $derived(String(row.name ?? ''))}
      {const shown = $derived(name || t('ui.table.row', { position: i + 1 }))}
      <tr
        data-row={i}
        class={{ dragged: dragged === i }}
        onkeydown={(event) => onkeydown(event, i)}
        ondragover={(event) => dragged !== null && event.preventDefault()}
        ondrop={(event) => {
          event.preventDefault()
          if (dragged !== null) move(dragged, i)
        }}
      >
        <td>
          {#if isFixed(row)}
            <span class="kind" title={t('ui.params.path')}><Icon name="arrow" small /></span>
          {:else}
            <!-- L'étiquette élargit la case à toute la cellule. -->
            <label class="check"><input type="checkbox" checked={!isOff(row)} aria-label={t(check, { name: shown })} aria-invalid={issuesIn(i, 'disabled').length > 0 || undefined} aria-describedby={issuesIn(i, 'disabled').length ? `${id}-${i}` : undefined} onchange={(event) => change(i, { disabled: !event.currentTarget.checked || undefined })} /></label>
          {/if}
        </td>
        <td data-cell="name">
          {#if isFixed(row)}
            <span class="fixed mono">{name}</span>
          {:else}
            <VariableField value={name} label={t('ui.table.name_of', { position: i + 1 })} {variables} isOff={isOff(row)} suggest={suggest.name} {...marks(i, 'name')} onchange={(text) => change(i, { name: text }, 'name')} onpaste={(event) => paste(event, i)} />
          {/if}
        </td>
        <td data-cell="value">
          {#if cell?.isFor(row)}
            {@render cell.content(row, i, (next) => put(i, next, 'value'))}
          {:else if isSensitive(row)}
            <SecretField {doc} field="{field}/{i}/value" name="secret" value={String(row.value ?? '')} label={t('ui.table.value_of', { name: shown })} isOff={isOff(row)} {...marks(i, 'value')} onchange={(text) => change(i, { value: text }, 'value')} place={(reference, spot) => place(key, spot, reference)} spot={secretSpot(rows, i)} isWanted={(spot) => isWanted(key, spot)} onpaste={(event) => paste(event, i)} />
          {:else}
            <VariableField value={String(row.value ?? '')} label={t('ui.table.value_of', { name: shown })} {variables} isOff={isOff(row)} suggest={suggest.value?.(row)} {...marks(i, 'value')} onchange={(text) => change(i, { value: text }, 'value')} onpaste={(event) => paste(event, i)} />
          {/if}
        </td>
        {#if showTypes}
          <td class="description"><VariableField value={String(row.contentType ?? '')} label={t('ui.body.type_of', { name: shown })} suggest="content-type" {variables} isOff={isOff(row)} placeholder={t(row.type === 'file' ? 'ui.body.type_by_file' : 'ui.body.type_none')} onchange={(text) => put(i, { ...row, contentType: text || undefined }, 'type')} /></td>
        {/if}
        {#if showDescriptions}
          <td class="description"><input value={descriptionOf(row)} aria-label={t('ui.table.description_of', { name: shown })} autocomplete="off" oninput={(event) => apply(rows.with(i, describe(row, event.currentTarget.value)), keys, `${key} description`)} /></td>
        {/if}
        {#if column}<td class="more">{@render column.content(row, i)}</td>{/if}
        <td data-cell="tools">
          {#if !isFixed(row)}
            <span class="tools-cell">
              <button
                type="button"
                class="grip"
                draggable="true"
                aria-haspopup="menu"
                aria-label={t('ui.table.move', { name: shown })}
                title={t('ui.table.move_hint')}
                onclick={(event) => openMenu(i, event.currentTarget)}
                ondragstart={(event) => {
                  dragged = i
                  event.dataTransfer?.setData('text/plain', name)
                }}
                ondragend={() => (dragged = null)}><Icon name="grip" /></button
              >
              <Button variant="icon" icon="close" label={t('ui.table.remove', { name: shown })} onclick={() => remove(i)} />
            </span>
          {/if}
        </td>
      </tr>
      {#if issuesIn(i).length}
        <tr class="issue"><td></td><td colspan={columns - 1}><div class="told"><Issues issues={issuesIn(i)} place="{field}/{i}" id="{id}-{i}" /></div></td></tr>
      {/if}
      {#if trouble?.isIn(i)}<tr class="issue"><td></td><td colspan={columns - 1}><div class="told">{@render trouble.content(i)}</div></td></tr>{/if}
    {/each}
  </tbody>
</table>

<style>
  table { table-layout: fixed }
  td { height: 30px; padding: 0 }
  td > :global(.field), td > :global(.secret) { height: 29px }
  /* Quand le tableau défile, les gestes d'une ligne restent au bord du volet : seuls ses textes passent dessous. Plus étroit, ils cacheraient la valeur. */
  @container (min-width: 520px) {
    th:last-child, tr:not(.issue) > td:last-child, .more { position: sticky; z-index: 1; right: 0; background: var(--bg2) }
    .more { right: 60px }
    td:not(.more, :last-child) :global(:is(input, button)) { scroll-margin-right: 60px }
    .extended td:not(.more, :last-child) :global(:is(input, button)) { scroll-margin-right: 128px }
  }
  /* Après : le survol et le déplacement colorent aussi les gestes. */
  tr:not(.issue):hover > td { background: var(--bg3) }
  /* Le problème se lit avec sa ligne : pas de trait entre les deux. */
  tr:has(+ .issue) td { border-bottom-color: transparent }
  .issue td, .issue:hover td { height: auto; padding: 0 10px 6px; background: none; border-right: 0 }
  /* Le tableau défile, pas ce qui ne va pas : son texte et son bouton tiennent dans le volet, case et barre de défilement déduites. */
  .told { position: sticky; left: 0; max-width: calc(100cqw - 60px) }
  tr.dragged:not(.issue) > td { background: var(--bg4) }
  th:first-child { width: 38px }
  th:nth-child(2) { width: var(--name, 38%) }
  .about { width: var(--about) }
  /* Avec des colonnes en plus, la valeur d'abord : le nom et la description ne prennent que ce qu'il leur faut. */
  .packed { --name: 140px; --about: 160px }
  @container (max-width: 520px) { .packed { --name: 120px } }
  @container (min-width: 800px) { .packed { --name: 200px; --about: 22% } }
  tr:not(.issue) td:nth-child(2) { border-right: 1px solid var(--rule) }
  th:last-child { width: 60px }
  .types { width: 136px }
  .more { width: 68px; padding: 0; text-align: center }
  .check { display: flex; align-items: center; height: 29px; padding-left: 14px; cursor: pointer }
  .kind { display: block; padding-left: 14px; color: var(--text3) }
  .fixed { padding: 0 10px; color: var(--key) }
  .tools-cell { display: flex; justify-content: flex-end; padding-right: 4px }
  .tools-cell :global(button) { color: var(--text3) }
  .grip { display: grid; place-items: center; width: 26px; height: 26px; border-radius: var(--r1); opacity: 0; cursor: grab }
  tr:hover .grip, .grip:focus-visible, .grip:focus { opacity: 1 }
  .grip:hover { background: var(--bg4); color: var(--text) }
  .description { border-left: 1px solid var(--rule) }
  .description input { width: 100%; height: 29px; padding: 0 10px; background: none; border: 0; color: var(--text2) }
</style>
