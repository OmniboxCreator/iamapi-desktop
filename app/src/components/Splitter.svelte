<script lang="ts">
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  type Props = {
    label: string
    /** Sens du trait, comme `aria-orientation`. */
    orientation: 'vertical' | 'horizontal'
    value: number
    min: number
    max: number
    step: number
    /** Valeur sous le pointeur. */
    at: (event: PointerEvent) => number
    onchange: (value: number) => void
    onreset: () => void
    /** Tailles proposées par le menu : régler sans glisser. */
    sizes: Array<{ value: number; label: string }>
  }
  let { label, orientation, value, min, max, step, at, onchange, onreset, sizes }: Props = $props()
  const { popups } = useWorkspace()
  let isDragging = $state(false)
  const clamp = (wanted: number) => Math.min(max, Math.max(min, wanted))

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' || event.key === ' ') showSizes(event.currentTarget as HTMLElement)
    else {
      const next = { ArrowLeft: value - step, ArrowUp: value - step, ArrowRight: value + step, ArrowDown: value + step, Home: min, End: max }[event.key]
      if (next === undefined) return
      onchange(clamp(next))
    }
    event.preventDefault()
  }

  function showSizes(anchor: HTMLElement) {
    const items = sizes.map((size) => ({ id: String(size.value), label: size.label, checked: Math.round(clamp(size.value)) === Math.round(value) }))
    popups.open({ anchor, label, items, pick: (id) => onchange(clamp(Number(id))) })
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (séparateur réglable : motif ARIA « window splitter ») -->
<div
  role="separator"
  tabindex="0"
  aria-label={label}
  aria-orientation={orientation}
  aria-valuenow={Math.round(value)}
  aria-valuemin={Math.round(min)}
  aria-valuemax={Math.round(max)}
  class={[orientation, { dragging: isDragging }]}
  title={t('ui.layout.hint')}
  {onkeydown}
  ondblclick={onreset}
  oncontextmenu={(event) => {
    event.preventDefault()
    showSizes(event.currentTarget)
  }}
  onpointerdown={(event) => {
    if (event.button !== 0) return
    event.currentTarget.setPointerCapture(event.pointerId)
    isDragging = true
  }}
  onpointermove={(event) => isDragging && onchange(clamp(at(event)))}
  onlostpointercapture={() => (isDragging = false)}
></div>

<style>
  div { position: relative; z-index: 3; background: var(--edge); touch-action: none }
  /* ::after se saisit sur 7 px ; ::before ne peint que 2 px au survol et 3 px au clavier. */
  div::before, div::after { content: ''; position: absolute }
  div::before { transition: background var(--quick) }
  /* Le trait seul se voit mal : une marque au milieu dit qu'il se déplace. */
  div::after { background: linear-gradient(var(--edge-strong) 0 0) center no-repeat }
  .vertical { cursor: col-resize }
  .vertical::after { inset: 0 -3px; background-size: 3px 28px }
  .vertical::before { inset: 0 -1px 0 0 }
  .horizontal { cursor: row-resize }
  .horizontal::after { inset: -3px 0; background-size: 28px 3px }
  .horizontal::before { inset: 0 0 -1px }
  div:hover::before, .dragging::before { background: var(--edge-strong) }
  div:focus-visible { outline: none }
  div:focus-visible::before { background: var(--focus) }
  .vertical:focus-visible::before { left: -1px }
  .horizontal:focus-visible::before { top: -1px }
</style>
