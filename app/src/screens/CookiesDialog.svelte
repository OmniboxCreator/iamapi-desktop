<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Choices from '../components/Choices.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import type { CollectionId, Cookie, Failure } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { bySite, cookieId, expiryText, hostOfDomain, matches } from '../lib/cookies'
  import { dateTime, failureText, number, plural, t } from '../lib/i18n.svelte'
  import { cancelChoice } from '../lib/state/dialogs.svelte'
  import { useWorkspace } from '../lib/state/context'
  import { Revealed } from '../lib/state/revealed.svelte'
  import { DOTS } from '../lib/template'
  import CookieForm from './CookieForm.svelte'

  /** Cookies en mémoire, un bocal par collection. `site` : celui que cite l'erreur d'où l'on vient. */
  let props: { jar: CollectionId | null; site: string } = $props()
  const ws = useWorkspace()
  /** shortcut: 100 lignes dessinées au plus, le reste par le filtre ; ne dessiner que les visibles si des bocaux pleins (3000) deviennent courants. */
  const LIMIT = 100
  /** Dessinées par vagues, une par image : cent d'un coup retiendraient la frappe sur un poste ancien. */
  const WAVE = 30
  let drawn = $state(WAVE)
  let jar = $state(untrack(() => props.jar))
  let filter = $state(untrack(() => props.site))
  let lists = $state.raw<ReadonlyMap<CollectionId | null, Array<Cookie>>>(new Map())
  let failure = $state.raw<Failure | null>(null)
  let chosen = $state.raw<ReadonlySet<string>>(new Set())
  /** `null` : la liste. `new` : un cookie à écrire. */
  let edited = $state.raw<Cookie | 'new' | null>(null)
  let now = $state(Date.now())
  let form: ReturnType<typeof CookieForm> | undefined = $state()
  let body: HTMLElement | undefined = $state()
  let input: HTMLInputElement | undefined = $state()
  const shown = new Revealed<{ id: string; value: string }>()

  const jars = $derived([...ws.collections.map(({ id, name }) => ({ id: id as CollectionId | null, label: name, icon: 'collection' as const })), { id: null, label: t('ui.cookies.no_collection'), icon: 'note' as const }])
  const jarName = $derived(jars.find(({ id }) => id === jar)?.label ?? '')
  const cookies = $derived(lists.get(jar) ?? null)
  const found = $derived((cookies ?? []).filter((cookie) => matches(cookie, filter)))
  const groups = $derived(bySite(found.slice(0, Math.min(drawn, LIMIT))))
  /** Seulement ceux que l'écran montre : rien ne se supprime sans être vu. */
  const toDelete = $derived(found.slice(0, LIMIT).filter(({ key }) => chosen.has(cookieId(key))))

  async function load(collection: CollectionId | null) {
    try {
      const list = await ws.api.cookiesList({ collection })
      lists = new Map(lists).set(collection, list)
      now = Date.now()
      if (collection !== jar) return
      failure = null
      if (isUntold) tell()
    } catch (reason) {
      if (collection === jar) failure = failureOf(reason)
    }
  }
  onMount(() => void Promise.all(jars.map(({ id }) => load(id))))
  $effect(() => shown.hide)
  $effect(() => {
    if (drawn >= Math.min(found.length, LIMIT)) return
    const wave = requestAnimationFrame(() => (drawn += WAVE))
    return () => cancelAnimationFrame(wave)
  })

  function search(text: string) {
    drawn = WAVE
    filter = text
  }
  /** Tapé avant que la liste soit lue, le filtre attend son compte : « 0 résultat » serait faux, et rien ne le corrigerait. */
  let isUntold = false
  function tell() {
    isUntold = cookies === null
    if (!isUntold) ws.dialogs.announce(plural('ui.count.results', found.length))
  }
  function clear() {
    search('')
    input?.focus()
  }

  function open(id: CollectionId | null) {
    shown.hide()
    chosen = new Set()
    drawn = WAVE
    jar = id
  }
  function choose(ids: Array<string>, isChosen: boolean) {
    const next = new Set(chosen)
    for (const id of ids) if (isChosen) next.add(id); else next.delete(id)
    chosen = next
  }
  function reveal(cookie: Cookie) {
    const id = cookieId(cookie.key)
    if (shown.value && shown.value.id !== id) shown.hide()
    void shown.toggle(async () => {
      const value = await ws.api.cookieReveal({ collection: jar, key: cookie.key }).catch((reason) => {
        failure = failureOf(reason)
        return null
      })
      return value === null ? null : { id, value }
    })
  }

  async function remove(list: Array<Cookie>, row = 0) {
    shown.hide()
    // Retenu : on peut en ouvrir un autre pendant l'attente, et c'est celui-ci qui a changé.
    const from = jar
    try {
      await ws.api.cookiesDelete({ collection: from, keys: list.map(({ key }) => key) })
    } catch (reason) {
      return void (failure = failureOf(reason))
    }
    if (from === jar) chosen = new Set()
    await load(from)
    ws.dialogs.say(plural('ui.cookies.deleted', list.length))
    if (from !== jar) return
    await tick()
    // La ligne part avec son bouton : le focus passe à celle qui prend sa place, sinon au filtre.
    const buttons = body?.querySelectorAll<HTMLElement>('[data-delete]')
    ;(buttons?.[Math.min(row, buttons.length - 1)] ?? input)?.focus()
  }
  async function removeAll() {
    const choice = await ws.dialogs.ask({
      title: t('ui.cookies.delete_title', { name: jarName }),
      text: t('ui.cookies.delete_text'),
      choices: [cancelChoice(), { id: 'delete', label: t('ui.cookies.delete_all'), style: 'strong' }],
      initial: 'cancel',
      warning: 'alert',
    })
    if (choice === 'delete') await remove(cookies ?? [])
  }

  function edit(cookie: Cookie | 'new') {
    shown.hide()
    edited = cookie
  }
  /** Retour à la liste ; `saved` : clé du cookie écrit dans le bocal `from`, quitté peut-être pendant l'écriture. */
  async function back(saved: string | null = null, from = jar) {
    edited = null
    if (saved) await load(from)
    await tick()
    const row = [...(body?.querySelectorAll<HTMLElement>('[data-id]') ?? [])].find((other) => other.dataset.id === saved)
    ;(row?.querySelector<HTMLElement>('[data-edit]') ?? input)?.focus()
  }
  /** Échap sort d'abord du formulaire, puis du dialogue. */
  function onkeydowncapture(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !edited) return
    event.preventDefault()
    void back()
  }
  const attributes = ({ secure, httpOnly, sameSite }: Cookie) => [...(secure ? ['Secure'] : []), ...(httpOnly ? ['HttpOnly'] : []), ...(sameSite ? [`SameSite=${sameSite.replace(/^./, (first) => first.toUpperCase())}`] : [])]
</script>

<svelte:window onblur={shown.hide} {onkeydowncapture} />

<Dialog title={edited === null ? t('ui.cookies.title') : edited === 'new' ? t('ui.cookies.new_title') : t('ui.cookies.edit_title')} icon="cookie" size="large" onclose={() => (ws.sheet = null)} onsubmit={() => edited && form?.submit()}>
  {#if edited}
    <CookieForm bind:this={form} {jar} cookie={edited === 'new' ? null : edited} site={filter} onback={back} />
  {:else}
    <p class="about">{t('ui.cookies.memory')}</p>
    <div class="board">
      {#if jars.length > 1}<div class="jars"><Choices label={t('ui.cookies.jar')} items={jars.map((item) => ({ ...item, hint: lists.has(item.id) ? number(lists.get(item.id)!.length) : undefined }))} value={jar} onchange={open} /></div>{/if}
      <section class="pane" aria-label={t('ui.cookies.list', { name: jarName })}>
        <div class="bar">
          <label class="box"><Icon name="search" /><span class="sr">{t('ui.cookies.filter')}</span><input bind:this={input} data-first type="text" value={filter} placeholder={t('ui.cookies.filter')} autocomplete="off" spellcheck="false" oninput={(event) => {
            search(event.currentTarget.value)
            tell()
          }} />{#if filter}<Button variant="icon" icon="close" label={t('ui.tree.clear_filter')} onclick={clear} />{/if}</label>
          <Button icon="plus" onclick={() => edit('new')}>{t('ui.cookies.add')}</Button>
          <span class="push">
            {#if toDelete.length}<Button onclick={() => remove(toDelete)}>{plural('ui.cookies.delete_chosen', toDelete.length)}</Button>{:else if cookies?.length}<Button variant="quiet" onclick={removeAll}>{t('ui.cookies.delete_all')}</Button>{/if}
          </span>
        </div>
        {#if failure}<p class="refusal bad" role="alert"><Icon name="alert" /><span>{failureText(failure)}</span></p>{/if}
        {#if cookies && !found.length}
          <div class="empty">
            {#if filter.trim() && cookies.length}<p>{t('ui.tree.no_match', { filter })}</p><Button onclick={clear}>{t('ui.tree.clear_filter')}</Button>{:else}<h2>{t('ui.cookies.none')}</h2><p>{t('ui.cookies.none_text')}</p>{/if}
          </div>
        {:else if found.length}
          <div class="scroll" bind:this={body}>
            <table>
              <thead><tr><td></td><th scope="col">{t('ui.table.name')}</th><th scope="col">{t('ui.table.value')}</th><th scope="col">{t('ui.cookies.expires')}</th><th scope="col" class="wide">{t('ui.cookies.attributes')}</th><td></td></tr></thead>
              {#each groups as { domain, cookies: own } (domain)}
                {const ids = $derived(own.map(({ key }) => cookieId(key)))}
                <tbody>
                  <tr class="site">
                    <td><label class="check"><input type="checkbox" checked={ids.every((id) => chosen.has(id))} aria-label={t('ui.cookies.choose_site', { name: domain })} onchange={(event) => choose(ids, event.currentTarget.checked)} /></label></td>
                    <th colspan="5" scope="rowgroup"><span class="mono">{hostOfDomain(domain)}</span> <span class="reach">{t(domain.startsWith('.') ? 'ui.cookies.site_wide' : 'ui.cookies.site_only')}</span></th>
                  </tr>
                  {#each own as cookie, i (ids[i])}
                    {const id = $derived(ids[i]!)}
                    {const { name, path } = $derived(cookie.key)}
                    {const isShown = $derived(shown.value?.id === id)}
                    <tr data-id={id} class={{ chosen: chosen.has(id) }}>
                      <td><label class="check"><input type="checkbox" checked={chosen.has(id)} aria-label={t('ui.cookies.choose', { name })} onchange={(event) => choose([id], event.currentTarget.checked)} /></label></td>
                      <td class="mono"><span class="cut" title={name}>{name}{#if path !== '/'}<span class="path">{path}</span>{/if}</span><span class="tags under">{#each attributes(cookie) as tag (tag)}<span class="tag">{tag}</span>{/each}</span></td>
                      <td class="mono"><span class="value"><span class={['cut', { open: isShown }]}>{isShown ? shown.value!.value : DOTS}</span><Button variant="icon" icon="eye" label={t(isShown ? 'ui.secret.hide_of' : 'ui.secret.show_of', { name })} aria-pressed={isShown} onclick={() => reveal(cookie)} /></span></td>
                      <td><span class="cut" title={cookie.expiresAt === null ? undefined : dateTime(cookie.expiresAt)}>{expiryText(cookie.expiresAt, now)}</span></td>
                      <td class="wide"><span class="tags">{#each attributes(cookie) as tag (tag)}<span class="tag">{tag}</span>{/each}</span></td>
                      <td><span class="acts"><Button variant="icon" icon="edit" label={t('ui.cookies.edit', { name })} data-edit onclick={() => edit(cookie)} /><Button variant="icon" icon="close" label={t('ui.cookies.delete', { name })} data-delete onclick={() => remove([cookie], found.indexOf(cookie))} /></span></td>
                    </tr>
                  {/each}
                </tbody>
              {/each}
            </table>
            {#if found.length > LIMIT}<p class="more">{t('ui.cookies.more', { shown: number(LIMIT), count: number(found.length) })}</p>{/if}
          </div>
        {/if}
      </section>
    </div>
  {/if}
  {#snippet footer()}
    {#if edited}
      <Button onclick={() => back()}>{t('ui.action.cancel')}<Keys keys={['Escape']} /></Button>
      <Button type="submit" variant="strong">{t('ui.action.save')}<Keys keys={['Enter']} /></Button>
    {:else}
      <Button onclick={() => (ws.sheet = null)}>{t('ui.action.close')}</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .about { flex: none; max-width: 760px; margin-bottom: var(--s4); color: var(--text2) }
  .board { flex: 1; min-height: 0; display: flex; gap: var(--s4) }
  .jars { flex: 0 0 216px; min-width: 0 }
  .pane { flex: 1; border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  .bar { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: var(--s3); padding: 8px; border-bottom: 1px solid var(--rule) }
  .bar .box { flex: 1 1 180px; max-width: 300px; height: 28px; padding-left: 8px; color: var(--text3) }
  .bar .box input { color: var(--text) }
  .bar .box :global(button) { height: 24px }
  .refusal { flex: none; display: flex; gap: 6px; padding: 10px 14px }
  table { table-layout: fixed }
  thead > tr > * { position: sticky; top: 0; z-index: 1; height: 26px; background: var(--bg2); border-bottom: 1px solid var(--rule) }
  thead td:first-child { width: 34px }
  thead td:last-child { width: 62px }
  th:nth-child(3) { width: 23% }
  th:nth-child(4) { width: 15% }
  th:nth-child(5) { width: 31% }
  td { padding: 0 10px }
  td:first-child { padding: 0 }
  .check { display: flex; align-items: center; height: 29px; padding-left: 12px; cursor: pointer }
  .site > * { background: var(--bg3); border-bottom: 1px solid var(--rule) }
  .site th { height: 30px; color: var(--text); font-size: var(--t3); overflow-wrap: anywhere }
  .reach { color: var(--text3); font-weight: 400; font-size: var(--t2) }
  tr:not(.site):hover td { background: var(--bg3) }
  .chosen td { background: var(--bg4) }
  .cut { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .path { margin-left: 8px; color: var(--text3) }
  .value { display: flex; align-items: center }
  .value .cut { flex: 1; min-width: 0 }
  .value .open { white-space: normal; overflow-wrap: anywhere; padding: 4px 0 }
  .tags { display: flex; flex-wrap: wrap; gap: 4px; padding: 4px 0 }
  .tag { padding: 1px 6px; border: 1px solid var(--edge); border-radius: var(--r1); color: var(--text2); font-size: var(--t1); line-height: 1.4; white-space: nowrap }
  .acts { display: flex; justify-content: flex-end; margin-right: -6px }
  .acts :global(button) { color: var(--text3) }
  .more { padding: 10px 14px; color: var(--text2) }
  /* Fenêtre étroite ou zoom fort : les bocaux passent au-dessus, et l'ensemble défile. */
  @media (max-width: 860px) {
    .board { flex: none; flex-direction: column }
    .jars { flex: none }
    .pane { flex: none }
  }
  /* Sans place pour leur colonne, les attributs passent sous le nom. */
  .under { display: none }
  @container (max-width: 560px) { .wide { display: none } .under:not(:empty) { display: flex; padding-top: 0 } }
</style>
