<script lang="ts">
  import type { Exchange } from '../lib/api'
  import { hostOf, laps, phaseName, ticks } from '../lib/exchange'
  import { duration, number, t } from '../lib/i18n.svelte'
  import { keepScroll } from '../lib/scroll'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc, exchange }: { doc: OpenDocument; exchange: Exchange } = $props()
  const ws = useWorkspace()
  const { timings } = $derived(exchange)
  const total = $derived(Math.max(1, timings.total))
  const percent = (ms: number) => `${(ms / total) * 100}%`
  const path = $derived(exchange.address.replace(/^\w+:\/\/[^/?]*/, '') || '/')
  const sent = $derived([`${exchange.method} ${path} ${exchange.version}`, ...exchange.sent.map((header) => `${header.name.toLowerCase()}: ${header.value}`)].join('\n'))
</script>

<div class="scroll" id="response-panel" role="tabpanel" aria-labelledby="response-timeline" {@attach keepScroll(ws, `${doc.id} ${exchange.response} timeline`)}>
  <div class="gantt" style:--step={percent(ticks(total)[1] ?? total)}>
    <div class="axis" aria-hidden="true"><span></span><span class="track">{#each ticks(total) as tick (tick)}<b style:left={percent(tick)}>{number(tick)}</b>{/each}</span><span>ms</span></div>
    {#each laps(timings) as lap (lap.phase)}
      <div><span>{phaseName(lap.phase)}</span><span class="track"><i class={{ wait: lap.phase === 'wait' }} style:left={percent(lap.start)} style:width={percent(lap.ms)}></i></span><span class="time">{duration(lap.ms)}</span></div>
    {/each}
    <div class="total"><span>{t('ui.timeline.total')}</span><span></span><span class="time">{duration(timings.total)}</span></div>
  </div>
  <section>
    <h3>{t('ui.timeline.connection')}</h3>
    <dl>
      <dt>{t('ui.timeline.server')}</dt><dd class="mono">{hostOf(exchange.address)}, {exchange.remote}</dd>
      {#if exchange.proxy || exchange.proxySource}<dt>{t('ui.timeline.proxy')}</dt><dd>{#if exchange.proxy}<span class="mono">{exchange.proxy}</span>{:else}{t('ui.timeline.no_proxy')}{/if}{#if exchange.proxySource && exchange.proxySource !== 'chosen'}, {t(`ui.timeline.by.${exchange.proxySource}`)}{/if}</dd>{/if}
      {#if exchange.clientCertificate}<dt>{t('ui.timeline.client_certificate')}</dt><dd>{exchange.clientCertificate.subject}<br /><span class="mono">{exchange.clientCertificate.fingerprint}</span></dd>{/if}
      {#if exchange.login}<dt>{t('ui.timeline.login')}</dt><dd>{exchange.login.protocol}</dd>{/if}
      {#if exchange.proxyLogin}<dt>{t('ui.timeline.proxy_login')}</dt><dd>{exchange.proxyLogin.protocol}</dd>{/if}
      <dt>{t('ui.timeline.protocol')}</dt><dd>{exchange.version}, {exchange.tls?.version ?? t('ui.timeline.plain')}</dd>
      {#if exchange.tls}<dt>{t('ui.timeline.certificate')}</dt><dd class={{ warn: exchange.tls.ignored }}>{exchange.tls.ignored ? t('ui.response.unverified') : t('ui.timeline.verified')}</dd>{/if}
    </dl>
  </section>
  {#if exchange.redirects.length}
    <section>
      <h3>{t('ui.timeline.redirects')}</h3>
      <dl>{#each exchange.redirects as redirect, i (i)}<dt>{redirect.status}</dt><dd class="mono">{redirect.address}</dd>{/each}</dl>
    </section>
  {/if}
  <section><h3>{t('ui.timeline.sent')}</h3><pre>{sent}</pre></section>
</div>

<style>
  .scroll { padding: var(--s4) 14px; display: grid; align-content: start; gap: var(--s5) }
  .gantt { display: grid; grid-template-columns: auto 1fr auto }
  .gantt > div { display: contents }
  .gantt > div > span { height: 26px; display: flex; align-items: center; white-space: nowrap }
  .gantt > div > span:first-child { padding-right: var(--s4) }
  .gantt > div > span:last-child { padding-left: var(--s4) }
  .track { position: relative; background-image: linear-gradient(90deg, var(--rule) 1px, transparent 1px); background-size: var(--step) 100% }
  .track i { position: absolute; height: 12px; min-width: 2px; border-radius: 2px; background: var(--network) }
  .track i.wait { background: var(--waiting) }
  .time { justify-content: flex-end; font-family: var(--mono) }
  .gantt .axis span { height: 18px; color: var(--text3); font: var(--t1)/1 var(--mono) }
  .axis .track { background: none }
  .axis b { position: absolute; transform: translateX(-50%) }
  .axis b:first-child { transform: none }
  .gantt .total span { border-top: 1px solid var(--rule); height: 30px; font-weight: 600 }
  h3 { font-size: var(--t3); margin-bottom: 6px }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 4px var(--s5); color: var(--text2) }
  dt { color: var(--text3) }
  dd { overflow-wrap: anywhere }
  pre { padding: 10px 12px; background: var(--bg3); border-left: 2px solid var(--edge-strong); font: var(--t2)/18px var(--mono); font-variant-ligatures: none; white-space: pre-wrap; overflow-wrap: anywhere; color: var(--text2) }
</style>
