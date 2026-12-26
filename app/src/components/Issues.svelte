<script lang="ts">
  import type { Failure } from '../lib/api'
  import { failureText, hasText, t } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'

  /** Ce que le cœur n'a pas su lire, au champ concerné. `place` : début des pointeurs que l'écran dit déjà. */
  let { issues, place, id }: { issues: Array<Failure>; place: string; id?: string } = $props()

  /** Le nom de la colonne ou du champ remplace le pointeur, qui ne parle qu'à qui connaît le fichier. */
  function text(issue: Failure): string {
    const rest = (issue.field ?? '').slice(place.length + 1)
    // Hors de sa ligne, le problème dit laquelle.
    const [, rank, inRow = rest] = rest.match(/^(?:data\/)?(\d+)\/(.+)$/) ?? []
    const key = `ui.field.${inRow}`
    const name = hasText(key) ? t(key) : inRow || t('ui.field.here')
    const path = rank ? t('ui.field.in_row', { position: Number(rank) + 1, field: name.charAt(0).toLowerCase() + name.slice(1) }) : name
    return failureText({ ...issue, params: { ...issue.params, path } })
  }
</script>

{#if issues.length}<div {id}>{#each issues as issue, i (i)}<p class="issue bad"><Icon name="alert" small /><span>{text(issue)}</span></p>{/each}</div>{/if}

<style>
  .issue { display: flex; gap: 6px; padding-top: 4px; font-size: var(--t2); line-height: 1.4 }
  .issue :global(svg) { margin-top: 1px }
</style>
