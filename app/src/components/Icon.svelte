<script lang="ts">
  import { ICONS, type IconName } from '../lib/icons'

  let { name, small = false }: { name: IconName; small?: boolean } = $props()
</script>

<svg viewBox="0 0 16 16" class={{ small, dots: name === 'more' || name === 'grip' }} aria-hidden="true"><path d={ICONS[name]} /></svg>

<style>
  svg { width: 16px; height: 16px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: round; stroke-linejoin: round; display: block }
  .small { width: 14px; height: 14px }
  .dots { stroke-width: 2 }
</style>
