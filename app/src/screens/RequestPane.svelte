<script lang="ts">
  import PaneTabs from '../components/PaneTabs.svelte'
  import { t } from '../lib/i18n.svelte'
  import { hasTags, issuesAt, type Part, PARTS, placeOf, readAt, TAGS } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { requestFile } from '../lib/state/workspace.svelte'
  import { paramsOf } from '../lib/url'
  import { clearAt } from '../lib/variables'
  import AuthPanel from './AuthPanel.svelte'
  import BodyPanel from './BodyPanel.svelte'
  import HeadersPanel from './HeadersPanel.svelte'
  import ParamsPanel from './ParamsPanel.svelte'
  import RequestSettings from './RequestSettings.svelte'
  import ScriptsPanel from './ScriptsPanel.svelte'
  import SeriesPanel from './SeriesPanel.svelte'
  import TestsPanel from './TestsPanel.svelte'
  import VariablesPanel from './VariablesPanel.svelte'

  /** Volets d'une requête, ou de ce que transmettent un dossier, la collection, un environnement. */
  let { doc, onposition }: { doc: OpenDocument; onposition: (line: number, column: number) => void } = $props()
  const ws = useWorkspace()

  const listAt = (place: string) => {
    const rows = place ? readAt(doc.value, place) : null
    return Array.isArray(rows) ? rows : null
  }
  function countOf(part: Part): number | undefined {
    const { http = {} } = requestFile(doc)
    const rows = part === 'params' ? paramsOf(String(http.url ?? ''), http.params ?? []) : ['headers', 'variables', 'scripts', 'tests'].includes(part) ? listAt(placeOf(doc.kind, part)) : null
    const kept = part === 'scripts' ? listAt(placeOf(doc.kind, 'extract')) : null
    // Ses propres variables se comptent dans la barre du volet, avec celles dont la requête hérite.
    const isTold = part === 'variables' && doc.kind === 'request'
    if ((!rows && !kept) || isTold) return undefined
    const active = (rows ?? []).filter((row) => row.disabled !== true && (part !== 'scripts' || row.code?.trim()))
    return active.length + (kept ?? []).filter((row) => row.disabled !== true).length
  }
  /** Champs à revoir dans ce volet : mal lus, ou dont le fichier porte la valeur en clair. */
  function issuesOf(part: Part): number {
    const place = placeOf(doc.kind, part)
    const clear = ['headers', 'auth', 'variables'].includes(part) ? clearAt(readAt(doc.value, place), place) : []
    const apart = part === 'settings' && hasTags(doc.kind) ? issuesAt(doc.issues, TAGS) : part === 'scripts' ? issuesAt(doc.issues, placeOf(doc.kind, 'extract')) : []
    return new Set([...[...issuesAt(doc.issues, place), ...apart].map((issue) => issue.field), ...clear]).size
  }
  const items = $derived(PARTS[doc.kind].map((id) => ({ id, label: t(`ui.request.${id}`), short: t(`ui.short.${id}`), count: countOf(id), issues: issuesOf(id) })))
  const Panel = $derived({ params: ParamsPanel, body: BodyPanel, headers: HeadersPanel, auth: AuthPanel, variables: VariablesPanel, scripts: ScriptsPanel, tests: TestsPanel, settings: RequestSettings, run: SeriesPanel }[ws.requestTab])
  const label = $derived(doc.kind === 'request' ? t('ui.request.label') : t('ui.parent.label'))
</script>

<section class="pane" aria-label={label} data-zone="request">
  <div class="tabs"><PaneTabs {label} prefix="request" {items} value={ws.requestTab} onchange={(id) => (ws.requestTab = id)} /></div>
  <div class="panel" id="request-panel" role="tabpanel" aria-labelledby="request-{ws.requestTab}">
    <!-- Une boucle d'un élément plutôt que `key` : un panneau quitté garde son document, et une réponse de Rust arrivée
         après un changement d'onglet ne s'écrit pas dans le suivant. -->
    {#each [doc] as own (own.id)}<Panel doc={own} {onposition} />{/each}
  </div>
</section>

<style>
  .tabs { display: flex; flex: none; height: var(--bar); padding: 0 2px; border-bottom: 1px solid var(--rule) }
  .panel { flex: 1; min-height: 0; display: flex; flex-direction: column }
</style>
