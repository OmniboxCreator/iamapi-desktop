<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Segments from '../components/Segments.svelte'
  import { type Key, t } from '../lib/i18n.svelte'
  import { type Field, type Form, PROTOCOLS, PROXY_AUTHS, splitProxy, USUAL_PORT } from '../lib/settings'
  import { useWorkspace } from '../lib/state/context'
  import { DOTS } from '../lib/template'

  /** `field` : celui où se poser en arrivant d'une erreur du proxy. */
  let { form = $bindable(), problems, field }: { form: Form; problems: Partial<Record<Field, Key>>; field: Field | null } = $props()
  const ws = useWorkspace()
  const hasPassword = untrack(() => ws.settings.proxy.hasPassword)
  /** `keep` : celui du coffre reste. `drop` : il sera oublié. `write` : le champ est ouvert. */
  let choice = $state<'keep' | 'drop' | 'write'>(hasPassword ? 'keep' : 'write')
  let input: HTMLInputElement | undefined = $state()
  let replace: HTMLButtonElement | undefined = $state()
  const isManual = $derived(form.mode === 'manual')
  const isScript = $derived(form.mode === 'script')
  /** Où se poser : un champ que le mode choisi ne montre pas n'existe pas. */
  const first = untrack(() => (field && !(field === 'script' ? isScript : isManual) ? 'mode' : field))

  /** Lu au moment d'enregistrer, jamais gardé ailleurs que dans son champ. `null` : rien à changer. */
  export const password = () => (choice === 'drop' ? '' : input?.value || null)

  async function change(next: typeof choice) {
    choice = next
    await tick()
    ;(next === 'write' ? input : replace)?.focus()
  }
  async function pick() {
    const picked = await ws.attempt(ws.api.proxyScriptPick())
    if (picked) form.script = picked
  }
  function onpaste(event: ClipboardEvent) {
    const parts = splitProxy(event.clipboardData?.getData('text/plain') ?? '')
    if (!parts) return
    event.preventDefault()
    Object.assign(form, parts)
  }
</script>

{#snippet text(name: 'host' | 'port' | 'username', label: Key, placeholder: string, note?: string)}
  <dt><label for="proxy-{name}">{t(label)}</label></dt>
  <dd>
    <span class={['box', { short: name === 'port' }]}><input id="proxy-{name}" class={{ mono: name !== 'username' }} data-first={first === name ? '' : undefined} inputmode={name === 'port' ? 'numeric' : undefined} autocomplete="off" spellcheck="false" {placeholder} bind:value={form[name]} aria-invalid={problems[name] !== undefined || undefined} aria-describedby="proxy-{name}-note" onpaste={name === 'host' ? onpaste : undefined} /></span>
    {#if problems[name]}<p class="note bad" id="proxy-{name}-note"><Icon name="alert" small />{t(problems[name])}</p>{:else if note}<p class="note" id="proxy-{name}-note">{note}</p>{/if}
  </dd>
{/snippet}

<dl class="settings">
  <dt id="proxy-mode">{t('ui.settings.proxy_mode')}</dt>
  <dd>
    <Segments labelledby="proxy-mode" isFirst={first === 'mode'} items={[{ id: 'system', label: t('ui.settings.proxy_system') }, { id: 'off', label: t('ui.settings.proxy_off') }, { id: 'manual', label: t('ui.settings.proxy_manual') }, { id: 'script', label: t('ui.settings.proxy_script') }]} value={form.mode} onchange={(mode) => (form.mode = mode)} />
    {#if !isManual && !isScript}<p class="note">{t(form.mode === 'system' ? 'ui.settings.proxy_system_text' : 'ui.settings.proxy_off_text')}</p>{/if}
  </dd>
  {#if isScript}
    <dt><label for="proxy-script">{t('ui.settings.proxy_script_place')}</label></dt>
    <dd>
      <span class="line"><span class="box wide"><input id="proxy-script" class="mono" data-first={first === 'script' ? '' : undefined} autocomplete="off" spellcheck="false" placeholder={t('ui.settings.proxy_script_example')} bind:value={form.script} aria-invalid={problems.script !== undefined || undefined} aria-describedby="proxy-script-note" /></span><Button onclick={pick}>{t('ui.settings.proxy_script_choose')}</Button></span>
      {#if problems.script}<p class="note bad" id="proxy-script-note"><Icon name="alert" small />{t(problems.script)}</p>{:else}<p class="note" id="proxy-script-note">{t('ui.settings.proxy_script_text')}</p>{/if}
    </dd>
  {/if}
  {#if isManual}
    <dt id="proxy-protocol">{t('ui.settings.proxy_protocol')}</dt>
    <dd><Segments labelledby="proxy-protocol" items={PROTOCOLS} value={form.protocol} onchange={(protocol) => (form.protocol = protocol)} /></dd>
    {@render text('host', 'ui.settings.proxy_host', t('ui.settings.proxy_host_example'), t('ui.settings.proxy_host_text'))}
    {@render text('port', 'ui.settings.proxy_port', String(USUAL_PORT[form.protocol]))}
    {#if form.protocol === 'http' || form.protocol === 'https'}
      <dt id="proxy-method">{t('ui.settings.proxy_method')}</dt>
      <dd>
        <Segments labelledby="proxy-method" items={PROXY_AUTHS} value={form.method} onchange={(method) => (form.method = method)} />
        {#if form.method === 'ntlm' || form.method === 'negotiate'}<p class="note">{t('ui.settings.proxy_session')}</p>{/if}
      </dd>
    {/if}
    {@render text('username', 'ui.settings.proxy_username', t('ui.settings.proxy_optional'))}
    <dt><label for="proxy-password">{t('ui.settings.proxy_password')}</label></dt>
    <dd>
      {#if choice === 'write'}
        <span class="line"><span class="box wide"><input id="proxy-password" bind:this={input} type="password" autocomplete="off" placeholder={t('ui.settings.proxy_optional')} aria-describedby="proxy-password-note" /></span>{#if hasPassword}<Button variant="quiet" onclick={() => change('keep')}>{t('ui.settings.proxy_password_keep')}</Button>{/if}</span>
      {:else}
        <span class="line">
          <span class="box wide fixed"><Icon name="lock" /><span class={{ gone: choice === 'drop' }}>{choice === 'drop' ? t('ui.settings.proxy_password_dropped') : DOTS}</span></span>
          <Button bind:element={replace} aria-describedby="proxy-password-note" onclick={() => change('write')}>{t('ui.settings.proxy_password_replace')}</Button>
          <Button variant="quiet" onclick={() => change(choice === 'keep' ? 'drop' : 'keep')}>{t(choice === 'keep' ? 'ui.settings.proxy_password_drop' : 'ui.settings.proxy_password_keep')}</Button>
        </span>
      {/if}
      <p class="note" id="proxy-password-note">{t(form.protocol === 'socks4' ? 'ui.settings.proxy_socks4' : 'ui.settings.proxy_password_text')}</p>
    </dd>
    <dt><label for="proxy-bypass">{t('ui.settings.proxy_bypass')}</label></dt>
    <dd>
      <span class="box"><input id="proxy-bypass" class="mono" autocomplete="off" spellcheck="false" placeholder={t('ui.settings.proxy_bypass_example')} bind:value={form.bypass} aria-describedby="proxy-bypass-note" /></span>
      <p class="note" id="proxy-bypass-note">{t('ui.settings.proxy_bypass_text')}</p>
    </dd>
  {/if}
</dl>
<p class="note rules">{t('ui.settings.proxy_exceptions_text')}</p>

<style>
  .short { width: 120px }
  .line .wide { width: auto; flex: 1 1 200px }
  .fixed { gap: 8px; padding: 0 10px; border-style: dashed }
  .fixed :global(svg) { color: var(--text3) }
  .gone { color: var(--text2) }
  .rules { max-width: 670px; margin-top: var(--s5); padding-top: var(--s4); border-top: 1px solid var(--rule) }
</style>
