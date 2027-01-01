<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import { type Key, plural, t } from '../lib/i18n.svelte'
  import { keysOf } from '../lib/shortcuts'
  import { useWorkspace } from '../lib/state/context'
  import { showEnvironments } from '../lib/state/environments'

  type Props = { zone: string; isFirst: boolean; isEditing: boolean; position: { line: number; column: number } }
  let { zone, isFirst, isEditing, position }: Props = $props()
  const ws = useWorkspace()

  /** Seulement ce qui n'est pas déjà écrit à l'écran. */
  const GO: Array<[Array<string>, Key]> = [
    [keysOf('environment'), 'ui.help.environment'],
    [keysOf('layout'), 'ui.help.layout'],
    [keysOf('tab'), 'ui.help.tabs'],
  ]
  const HELP: Record<string, Array<[Array<string>, Key]>> = {
    tree: [
      [['↑', '↓'], 'ui.help.browse'],
      [['←', '→'], 'ui.help.fold'],
      [['Enter'], 'ui.help.open'],
      [['F2'], 'ui.help.rename'],
      [keysOf('filter'), 'ui.help.filter'],
    ],
    tabs: [
      [['←', '→'], 'ui.help.next_tab'],
      [['Delete'], 'ui.help.close'],
      [keysOf('new'), 'ui.help.new'],
    ],
    home: [[keysOf('new'), 'ui.help.empty']],
  }
  /** Un élément coupé attend sa place : seuls ces deux gestes comptent. */
  const CUT: Array<[Array<string>, Key]> = [
    [['Control', 'V'], 'ui.help.paste'],
    [['Escape'], 'ui.help.uncut'],
  ]
  /** Dans un éditeur, Tab met en retrait : dire comment en sortir. */
  const LEAVE: [Array<string>, Key] = [['Escape', 'Tab'], 'ui.help.leave_editor']
  const help = $derived([
    ...(ws.doc && ws.sends.of(ws.doc.id).current ? ([[keysOf('cancel'), 'ui.help.cancel']] as Array<[Array<string>, Key]>) : []),
    ...(ws.doc && ws.series.of(ws.doc.id).isRunning ? ([[keysOf('cancel'), 'ui.series.stop']] as Array<[Array<string>, Key]>) : []),
    ...(ws.popups.aim ? ([[keysOf('variable'), ws.popups.aim === 'edit' ? 'ui.variables.edit' : 'ui.extract.title']] as Array<[Array<string>, Key]>) : []),
    ...(isEditing ? [LEAVE] : []),
    ...(zone === 'tree' && ws.cut ? CUT : (HELP[zone] ?? (isFirst ? HELP.home! : GO))),
    [keysOf('nextPane'), 'ui.help.next_pane'] as [Array<string>, Key],
    [keysOf('settings'), 'ui.settings.title'] as [Array<string>, Key],
    [keysOf('cookies'), 'ui.cookies.title'] as [Array<string>, Key],
  ])
  const { message } = $derived(ws.dialogs)
  const isVaultClosed = $derived(ws.vault.type === 'locked' || ws.vault.type === 'unavailable')
  const VAULT: Record<string, Key> = { opening: 'ui.vault.opening', ready: 'ui.vault.ready', locked: 'ui.vault.locked', unavailable: 'ui.vault.unavailable' }
</script>

<footer>
  <button type="button" class="environment" aria-haspopup="menu" aria-label={t('ui.environment.change', { name: ws.environmentName })} onclick={(event) => showEnvironments(ws, event.currentTarget)} title={ws.environmentName}><Icon name={ws.look.icon} /><span class="cut">{ws.environmentName}</span></button>
  {#if ws.doc && !message?.isFailure}<span class="path"><span>{ws.crumbs(ws.doc).join(' / ')}</span></span>{/if}
  {#if ws.unsaved.length}<span>{plural(ws.unsaved.every((doc) => doc.kind === 'request') ? 'ui.count.unsaved' : 'ui.count.to_save', ws.unsaved.length)}</span>{/if}
  {#if isVaultClosed && !isFirst}
    <!-- Fermé, il demande un geste : un bouton, pas un simple état. -->
    <button type="button" class="vault closed" aria-haspopup="dialog" title={t('ui.vault.act')} onclick={() => ws.gate.ask({ about: 'vault', isGesture: false })}><Icon name="lock" /><span class="label">{t(VAULT[ws.vault.type]!)}</span></button>
  {:else if !isFirst}
    <span class="vault" title={t(VAULT[ws.vault.type]!)}><Icon name="lock" /><span class="label short">{t(VAULT[ws.vault.type]!)}</span></span>
  {/if}
  {#if position.line}<span class="mono">{t('ui.editor.position', position)}</span>{/if}
  {#if message}
    <span class={['message', { bad: message.isFailure }]} title={message.text}>
      {#if message.isFailure}<Icon name="alert" />{/if}<span class="cut">{message.text}</span>
      {#if message.isFailure}<Button variant="icon" icon="close" label={t('ui.action.close')} onclick={() => ws.dialogs.dismiss()} />{/if}
    </span>
  {/if}
  <span class="help">
    {#each help as [keys, label] (label)}<span><Keys {keys} isSpoken /> {t(label)}</span>{/each}
  </span>
</footer>

<style>
  footer { position: relative; grid-area: 4 / 1 / 5 / 4; display: flex; align-items: center; background: var(--bg0); border-top: 1px solid var(--edge); color: var(--text2); font-size: var(--t2); white-space: nowrap; min-width: 0 }
  footer > * { height: 100%; display: flex; align-items: center; gap: 6px; padding: 0 10px; flex: none }
  .environment { background: var(--env); color: var(--env-ink); font-weight: 700 }
  .environment:focus-visible { outline-color: var(--env-ink); outline-offset: -3px }
  .closed { color: var(--warn); text-decoration: underline; text-underline-offset: 3px }
  .closed:hover { background: var(--bg3); color: var(--text) }
  .path { min-width: 0; flex: 0 1 auto; overflow: hidden }
  .path span { overflow: hidden; text-overflow: ellipsis }
  .cut { min-width: 0; overflow: hidden; text-overflow: ellipsis }
  .environment { max-width: 240px }
  .message { color: var(--text); font-weight: 600; min-width: 0; flex: 0 1 auto }
  .message.bad { color: var(--bad) }
  .message :global(button) { height: 22px; width: 22px }
  /* Une aide qui ne tient plus passe à la rangée suivante, cachée : jamais une touche ou un mot coupé. */
  .help { flex: 1 1 0; min-width: 0; flex-wrap: wrap; justify-content: flex-end; column-gap: var(--s4); row-gap: 0; overflow: hidden }
  .help::before { content: ''; height: 25px; margin-right: calc(-1 * var(--s4)) }
  .help > span { display: flex; align-items: center; gap: 6px; height: 25px }
  /* L'état du coffre reste lu ; il reste écrit s'il demande un geste. */
  @media (max-width: 1240px) {
    .vault .short { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%) }
    .path { display: none }
  }
</style>
