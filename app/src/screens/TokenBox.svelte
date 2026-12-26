<script lang="ts">
  import { tick } from 'svelte'
  import BrowserWait from '../components/BrowserWait.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import type { Failure } from '../lib/api'
  import type { IconName } from '../lib/icons'
  import { clock, dateTime, failureText, number, t } from '../lib/i18n.svelte'
  import { askToken, cancelToken, forgetToken } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  type Props = {
    doc: OpenDocument
    /** Échec de la dernière demande. */
    failure: Failure | null
    /** Son champ le dit déjà, en rouge : ici, sans l'annoncer une seconde fois. */
    isAtField: boolean
    /** Le fichier interdit d'en demander un à l'envoi : à faire d'ici. */
    isManual: boolean
  }
  /** État du jeton OAuth 2.0, jamais sa valeur : elle ne sort pas de Rust. */
  let { doc, failure, isAtField, isManual }: Props = $props()
  const ws = useWorkspace()
  const token = $derived(ws.contexts.of(doc.id).token)
  const { asking } = $derived(ws.tokens.of(doc.id))

  const LONGEST_MS = 2 ** 31 - 1
  // Un jeton qui expire pendant qu'on le regarde ne doit plus se dire valable.
  $effect(() => {
    const left = token?.state === 'valid' && token.expiresAt !== null ? token.expiresAt - Date.now() : null
    if (left === null || left > LONGEST_MS) return
    const timer = setTimeout(() => void ws.contexts.refresh(doc), Math.max(0, left) + 50)
    return () => clearTimeout(timer)
  })

  let button: HTMLButtonElement | undefined = $state()
  /** Le bouton part avec le jeton : le focus passe à son voisin. */
  async function forget() {
    await forgetToken(ws, doc)
    await tick()
    if (token?.state === 'none') button?.focus()
  }

  let elapsed = $state(0)
  $effect(() => {
    if (!asking) return
    const { startedAt } = asking
    const tick = () => (elapsed = Date.now() - startedAt)
    tick()
    const timer = setInterval(tick, 500)
    return () => clearInterval(timer)
  })

  const moment = (at: number) => (new Date(at).toDateString() === new Date().toDateString() ? clock(at) : dateTime(at))
  const shown = $derived.by((): { icon: IconName; tone: string; text: string; more: string } => {
    const next = t(isManual ? 'ui.token.by_hand' : 'ui.token.at_send')
    if (!token) return { icon: 'key', tone: '', text: t('ui.token.unknown'), more: '' }
    if (token.state === 'none') return { icon: 'key', tone: '', text: t('ui.token.none'), more: next }
    if (token.state === 'expired') return { icon: 'clock', tone: 'warn', text: token.expiresAt === null ? t('ui.token.expired') : t('ui.token.expired_at', { time: moment(token.expiresAt) }), more: next }
    return { icon: 'check', tone: 'good', text: token.expiresAt === null ? t('ui.token.valid') : t('ui.token.valid_until', { time: moment(token.expiresAt) }), more: '' }
  })
</script>

<div class="token">
  <div class="line">
    {#if asking}
      <span class="state"><Icon name="clock" /><span>{t(asking.isBrowsing ? 'ui.token.browser' : 'ui.token.asking')}</span><span class="mono elapsed">{t('ui.unit.seconds', { value: number(elapsed / 1000) })}</span></span>
    {:else}
      <span class="state {shown.tone}"><Icon name={shown.icon} /><span>{shown.text}</span></span>
    {/if}
    <span class="push actions">
      {#if !asking && token && token.state !== 'none'}<Button variant="quiet" onclick={forget}>{t('ui.token.forget')}</Button>{/if}
      <!-- Un seul bouton, qui garde le focus. Le second clic d'un double clic n'annule pas ce que le premier demande. -->
      <Button bind:element={button} onclick={(event) => event.detail < 2 && (asking ? cancelToken(ws, doc) : askToken(ws, doc))}>{asking ? t('ui.action.cancel') : t('ui.advice.token')}</Button>
    </span>
  </div>
  {#if asking?.isBrowsing}
    <BrowserWait send={asking.id} />
  {:else if !asking && failure}
    <p class="bad failure" role={isAtField ? undefined : 'alert'}><Icon name="alert" small /><span>{failureText(failure)}</span></p>
  {:else if !asking && shown.more}
    <p class="more">{shown.more}</p>
  {/if}
</div>

<style>
  .token { display: grid; gap: var(--s3); padding: 6px 6px 6px 10px; border: 1px solid var(--rule); border-radius: var(--r2); line-height: 1.4 }
  .line { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s2) var(--s3) }
  .state { display: flex; align-items: center; gap: 6px; min-height: 26px }
  .elapsed { flex: none; white-space: nowrap; color: var(--text2) }
  .actions { display: flex; gap: var(--s2) }
  .more { color: var(--text2) }
  .failure { display: flex; gap: 6px }
  .failure :global(svg) { margin-top: 2px }
</style>
