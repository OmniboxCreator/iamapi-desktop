<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Issues from '../components/Issues.svelte'
  import type { EnvironmentFile } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { derive, environmentLook, paint } from '../lib/color'
  import { moved } from '../lib/entries'
  import { failureText, type Key, t } from '../lib/i18n.svelte'
  import { issuesAt, writeAt } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { createItem } from '../lib/state/items'
  import ClientCertificates from './ClientCertificates.svelte'
  import RequestPane from './RequestPane.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const file = $derived(doc.value as EnvironmentFile)
  const collection = $derived(ws.collectionOf(doc))
  const environments = $derived(collection?.environments ?? [])
  const self = $derived(environments.find((environment) => environment.path === doc.path) ?? null)
  const others = $derived(environments.filter((environment) => environment.path !== doc.path))

  // ---- Couleur : dans le fichier, donc la même pour toute l'équipe

  const COLORS: Array<[string, Key]> = [
    ['#FF5A36', 'ui.color.red'],
    ['#FF9A3D', 'ui.color.orange'],
    ['#FFD23F', 'ui.color.yellow'],
    ['#7ED957', 'ui.color.green'],
    ['#45D9F2', 'ui.color.cyan'],
    ['#5B9BFF', 'ui.color.blue'],
    ['#A98BFF', 'ui.color.purple'],
    ['#FF8AD1', 'ui.color.pink'],
  ]
  const color = $derived(String(file.color ?? ''))
  const automatic = $derived(environmentLook({ name: doc.name, color: null }, ws.scheme))
  /** Couleur en cours de frappe, tant qu'elle ne se lit pas : elle n'a rien à faire dans un fichier partagé. */
  let typed = $state<string | null>(null)
  function setColor(value: string | undefined) {
    typed = null
    ws.documents.editValue(doc, (old) => writeAt(old, '/color', value))
  }
  function typeColor(text: string) {
    if (!text || isColor(text)) setColor(text || undefined)
    else typed = text
  }
  const isColor = (text: string) => /^#[0-9a-f]{6}$/i.test(text)
  const custom = $derived(typed ?? (COLORS.some(([value]) => value === color.toUpperCase()) ? '' : color))
  const isWrong = $derived(custom !== '' && !isColor(custom))

  // ---- Protection : un choix de ce poste, écrit aussitôt

  let refusal = $state('')
  async function protect(box: HTMLInputElement) {
    refusal = ''
    try {
      await ws.api.environmentProtect({ collection: collection!.id, environment: doc.path!, protected: box.checked })
    } catch (reason) {
      refusal = failureText(failureOf(reason))
      // Rien n'a changé dans l'état : la case, elle, annoncerait une protection qui n'existe pas.
      box.checked = self?.protected ?? false
    }
  }

  // ---- Parents : Rust les suit, et dit lequel manque ou lequel boucle

  const parents = $derived((file.extends === undefined || file.extends === null ? [] : [file.extends].flat()).map(String))
  const unread = $derived(ws.contexts.of(doc.id).unread)
  const defect = $derived(unread?.code.startsWith('run.environment_') ? unread : null)
  const pathOf = (name: string) => environments.find((environment) => environment.path === `environments/${name}.yml`)?.path
  const open = (path: string) => ws.open(collection!.id, path, true)
  let add: HTMLButtonElement | undefined = $state()
  /** `extends` désigne un environnement par le nom de son fichier. */
  const candidates = $derived(others.map(({ path, name }) => ({ id: path.replace(/^environments\/|\.yml$/g, ''), label: name })).filter(({ id }) => !parents.includes(id)))
  function inherit(names: Array<string>) {
    ws.documents.editValue(doc, (old) => writeAt(old, '/extends', names.length > 1 ? names : names[0]))
    // Les variables héritées ne sont plus les mêmes.
    ws.contexts.schedule(doc, true)
  }
  const showCandidates = () => ws.popups.open({ anchor: add!, label: t('ui.environment.add_parent'), items: candidates, pick: (id) => inherit([...parents, id]) })
  function drop(i: number) {
    // Avant que la ligne parte avec son bouton.
    add?.focus()
    inherit(parents.toSpliced(i, 1))
  }
</script>

<div class="editor">
  <RequestPane {doc} onposition={() => {}} />
  <section class="pane side" aria-label={t('ui.environment.settings')}>
    <h2>{t('ui.environment.settings')}</h2>
    <div class="scroll">
      <div class="group">
        <h3 id="environment-color">{t('ui.environment.color')}</h3>
        <div class="colors" role="group" aria-labelledby="environment-color">
          <button type="button" class="automatic" aria-pressed={color === ''} {@attach paint(automatic)} onclick={() => setColor(undefined)}><span class="swatch"><Icon name={automatic.icon} small /></span>{t('ui.color.automatic')}</button>
          {#each COLORS as [value, name] (value)}
            <button type="button" class="swatch" aria-pressed={color.toUpperCase() === value} aria-label={t(name)} title={t(name)} {@attach paint(derive(value, ws.scheme))} onclick={() => setColor(value)}>{#if color.toUpperCase() === value}<Icon name="check" small />{/if}</button>
          {/each}
        </div>
        <label class="hex"><span>{t('ui.color.custom')}</span><span class="box"><input class="mono" value={custom} placeholder="#RRGGBB" maxlength="7" spellcheck="false" autocomplete="off" aria-invalid={isWrong || undefined} aria-describedby={isWrong ? 'color-format' : undefined} oninput={(event) => typeColor(event.currentTarget.value.trim())} /></span></label>
        {#if isWrong}<p class="note bad" id="color-format"><Icon name="alert" small /><span>{t('ui.color.format')}</span></p>{/if}
        <Issues issues={issuesAt(doc.issues, '/color')} place="/color" />
        <p class="note">{t('ui.color.shared')}</p>
      </div>

      <div class="group">
        <h3>{t('ui.environment.protection')}</h3>
        <label class="protect"><input type="checkbox" checked={self?.protected ?? false} disabled={!self} aria-describedby={refusal ? 'protect-failure' : undefined} onchange={(event) => protect(event.currentTarget)} />{t('ui.environment.protect')}</label>
        {#if refusal}<p class="note bad" id="protect-failure" role="alert"><Icon name="alert" small /><span>{refusal}</span></p>{/if}
        <p class="note">{t('ui.environment.protect_text')}</p>
      </div>

      <div class="group">
        <h3 id="environment-parents">{t('ui.environment.parents')}</h3>
        {#if parents.length}
          <ol aria-labelledby="environment-parents">
            {#each parents as name, i (i)}
              {const path = $derived(pathOf(name))}
              <li>
                <span class="rank mono">{i + 1}</span>{#if path}<button type="button" class="link" onclick={() => open(path)}>{name}</button>{:else}<span class="bad">{name}</span>{/if}
                <span class="push">
                  {#if i}<Button variant="icon" icon="up" label={t('ui.action.on', { action: t('ui.table.up'), label: name })} onclick={() => inherit(moved(parents, i, i - 1))} />{/if}
                  <Button variant="icon" icon="close" label={t('ui.table.remove', { name })} onclick={() => drop(i)} />
                </span>
              </li>
            {/each}
          </ol>
          {#if defect}<p class="note bad" role="alert"><Icon name="alert" small /><span>{failureText(defect)}</span></p>{/if}
          <Issues issues={issuesAt(doc.issues, '/extends')} place="/extends" />
        {/if}
        <p class="note">{t(parents.length > 1 ? 'ui.environment.parents_text' : parents.length ? 'ui.environment.parent_text' : 'ui.environment.no_parent')}</p>
        <p class="more"><Button bind:element={add} variant="quiet" icon="plus" aria-haspopup="menu" aria-disabled={!candidates.length || undefined} onclick={() => candidates.length && showCandidates()}>{t('ui.environment.add_parent')}</Button></p>
      </div>

      <div class="group">
        <h3>{t('ui.certificates.title')}</h3>
        <ClientCertificates {doc} />
      </div>

      <div class="group">
        <h3>{t('ui.environment.others')}</h3>
        {#each others as environment (environment.path)}
          {const look = $derived(environmentLook(environment, ws.scheme))}
          <button type="button" class="other" {@attach paint(look)} onclick={() => open(environment.path)}>
            <span class="swatch"><Icon name={look.icon} small /></span><span class="name">{environment.name}</span>
            {#if environment.protected}<span class="guard"><Icon name="production" small /><span class="sr">, {t('ui.environment.protected')}</span></span>{/if}
          </button>
        {/each}
        <p class="more"><Button variant="quiet" icon="plus" onclick={() => createItem(ws, collection!.id, '', 'environment')}>{t('ui.item.new_environment')}</Button></p>
      </div>
    </div>
  </section>
</div>

<style>
  .editor { flex: 1 0 0; min-height: 321px; display: grid; grid-template-columns: minmax(0, 1fr) 320px }
  .side { border-left: 1px solid var(--edge) }
  h2 { flex: none; display: flex; align-items: center; height: var(--bar); padding: 0 14px; font-size: var(--t3); border-bottom: 1px solid var(--rule) }
  h3 { margin-bottom: var(--s3); font-size: var(--t2); color: var(--text3); font-weight: 500 }
  .group { padding: var(--s4) 14px; border-bottom: 1px solid var(--rule) }
  .group:last-child { border-bottom: 0 }
  .note { line-height: 1.4 }
  .colors { display: flex; flex-wrap: wrap; align-items: center; gap: 6px }
  .swatch { display: grid; place-items: center; flex: none; width: 22px; height: 22px; border-radius: var(--r1); background: var(--env); color: var(--env-ink) }
  .colors > .swatch { outline-offset: 2px }
  .colors > .swatch[aria-pressed='true'] { box-shadow: 0 0 0 2px var(--bg2), 0 0 0 4px var(--text) }
  .automatic { display: flex; align-items: center; gap: 6px; width: 100%; height: 30px; padding: 0 4px; border: 1px solid transparent; border-radius: var(--r2); text-align: left }
  .automatic:hover { background: var(--bg3) }
  .automatic[aria-pressed='true'] { background: var(--bg4); border-color: var(--edge-strong) }
  .hex { display: flex; align-items: center; gap: var(--s3); margin-top: 10px; color: var(--text2) }
  .hex .box { flex: 0 1 120px; height: 26px }
  .protect { display: flex; align-items: center; gap: var(--s3); min-height: 24px; cursor: pointer }
  li { display: flex; align-items: center; gap: var(--s3); min-height: 24px }
  .rank { color: var(--text3); font-size: var(--t2) }
  .link { text-decoration: underline; text-underline-offset: 3px }
  .link:hover { color: var(--env-text) }
  .other { display: flex; align-items: center; gap: var(--s3); width: 100%; height: 30px; padding: 0 4px; border-radius: var(--r2); text-align: left }
  .other:hover { background: var(--bg3) }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis }
  .guard { color: var(--env-text) }
  .more { margin: 4px 0 0 -4px }
  @media (max-width: 1000px) {
    .editor { grid-template: minmax(240px, 1fr) auto / minmax(0, 1fr); flex: 1 0 auto }
    .side { border-left: 0; border-top: 1px solid var(--edge) }
  }
</style>
