<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import type { FileText, OmittedHeader } from '../lib/api'
  import { AUTOMATIC, sameName, withOmitted } from '../lib/headers'
  import { t } from '../lib/i18n.svelte'
  import { targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  type Props = {
    doc: OpenDocument
    /** `omitHeaders` de ce document. */
    omitted: Array<FileText>
    /** Ceux des niveaux au-dessus : rien ici ne les remet. */
    inherited: Array<OmittedHeader>
    onchange: (omitted: Array<FileText> | undefined) => void
  }
  /** En-têtes que l'envoi ajoute de lui-même, retirables un par un. */
  let { doc, omitted, inherited, onchange }: Props = $props()
  const ws = useWorkspace()
  const sent = $derived(ws.contexts.of(doc.id).preview?.headers ?? [])

  const rows = $derived(
    AUTOMATIC.map((name) => {
      const above = inherited.find((other) => sameName(other.name, name))
      const isOut = above !== undefined || omitted.some((other) => sameName(other, name))
      const header = sent.find((other) => sameName(other.name, name))
      // Écrit par l'utilisateur, il part quoi qu'il arrive : le retirer d'ici n'y changerait rien.
      const owner = header?.origin ? targetName(ws, header.origin.path) : null
      const note = above ? t('ui.settings.omitted_by', { place: targetName(ws, above.origin.path) }) : owner ? t('ui.settings.written_by', { place: owner }) : isOut ? '' : (header?.value ?? '')
      return { name, isOut, isLocked: above !== undefined || owner !== null, isSent: owner !== null || !isOut, note, isValue: !above && !owner }
    }),
  )
</script>

<ul>
  {#each rows as { name, isOut, isLocked, isSent, note, isValue } (name)}
    <li>
      <label class={{ locked: isLocked }}>
        <input type="checkbox" checked={isSent} disabled={isLocked} aria-label={t('ui.table.send', { name })} onchange={() => onchange(withOmitted(omitted, name, !isOut))} />
        <span class={['mono name', { out: !isSent }]}>{name}</span>
        <span class={['value', { mono: isValue }]}>{#if isLocked}<Icon name="lock" small />{/if}<span class="text">{note}</span></span>
      </label>
      {#if name === 'Content-Length' && isOut && !isLocked}<p>{t('ui.settings.no_length')}</p>{/if}
    </li>
  {/each}
</ul>

<style>
  ul { border: 1px solid var(--rule); border-radius: var(--r2) }
  li + li { border-top: 1px solid var(--rule) }
  label { display: flex; align-items: center; gap: var(--s3); min-height: 28px; padding: 0 10px; cursor: pointer }
  .locked, .locked input { cursor: default }
  .name { flex: none; width: 124px; color: var(--key); font-size: var(--t2) }
  .out { color: var(--text3); text-decoration: line-through }
  .value { display: flex; align-items: center; gap: 4px; min-width: 0; color: var(--text2); font-size: var(--t2) }
  .text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  p { padding: 0 10px 6px 34px; color: var(--text2); font-size: var(--t2) }
</style>
