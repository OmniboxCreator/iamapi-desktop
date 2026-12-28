<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import Segments from '../components/Segments.svelte'
  import { type Key, t } from '../lib/i18n.svelte'
  import type { Field, Form } from '../lib/settings'

  let { form = $bindable(), problems, field }: { field: Field | null; form: Form; problems: Partial<Record<Field, Key>> } = $props()
  const NUMBERS = [
    { name: 'timeout', label: 'ui.settings.timeout', unit: 'ui.settings.timeout_unit' },
    { name: 'maxRedirects', label: 'ui.settings.max_redirects', unit: 'ui.settings.max_redirects_unit' },
  ] as const
</script>

{#snippet whole({ name, label, unit }: (typeof NUMBERS)[number])}
  <dt><label for="sending-{name}">{t(label)}</label></dt>
  <dd>
    <span class="line">
      <span class="box"><input id="sending-{name}" class="mono" inputmode="numeric" autocomplete="off" bind:value={form[name]} aria-invalid={problems[name] !== undefined || undefined} aria-describedby="sending-{name}-note" /></span>
      <span class="unit">{t(unit)}</span>
    </span>
    {#if problems[name]}<p class="note bad" id="sending-{name}-note"><Icon name="alert" small />{t(problems[name])}</p>{/if}
  </dd>
{/snippet}

<p class="lead">{t('ui.settings.for_all')}</p>
<dl class="settings">
  {@render whole(NUMBERS[0])}
  <dt id="sending-redirects">{t('ui.settings.follow_redirects')}</dt>
  <dd><Segments labelledby="sending-redirects" items={[{ id: 'yes', label: t('ui.settings.yes') }, { id: 'no', label: t('ui.settings.no') }]} value={form.followRedirects ? 'yes' : 'no'} onchange={(id) => (form.followRedirects = id === 'yes')} /></dd>
  {@render whole(NUMBERS[1])}
  <dt id="sending-tls">{t('ui.settings.certificates')}</dt>
  <dd>
    <Segments labelledby="sending-tls" items={[{ id: 'yes', label: t('ui.settings.verify_all') }, { id: 'no', label: t('ui.settings.no_verify_all') }]} value={form.verifyTls ? 'yes' : 'no'} onchange={(id) => (form.verifyTls = id === 'yes')} />
    {#if !form.verifyTls}<p class="note warning" role="alert"><Icon name="alert" /><span>{t('ui.settings.no_verify_all_text')}</span></p>{/if}
    <p class="note">{t('ui.settings.verify_all_text')}</p>
  </dd>
  <dt><label for="sending-globals">{t('ui.settings.globals')}</label></dt>
  <dd>
    <textarea id="sending-globals" class="mono" rows="4" autocomplete="off" spellcheck="false"
      placeholder={'{"region":"eu","limit":25}'} bind:value={form.globalVariables}
      data-first={field === 'globalVariables' ? '' : undefined}
      aria-invalid={problems.globalVariables !== undefined || undefined}
      aria-describedby="sending-globals-note"></textarea>
    <div id="sending-globals-note">
      <p class="note">{t('ui.settings.globals_hint')}</p>
      {#if problems.globalVariables}<p class="note bad"><Icon name="alert" small />{t(problems.globalVariables)}</p>{/if}
    </div>
  </dd>
</dl>

<style>
  textarea { width: 100%; resize: vertical; padding: 6px; border: 1px solid var(--edge-strong); border-radius: var(--r2); background: var(--bg1); color: var(--text) }
  .lead { margin-bottom: var(--s5); color: var(--text2) }
</style>
