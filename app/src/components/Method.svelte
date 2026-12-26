<script lang="ts">
  let { method }: { method: string } = $props()
  const COLORS: Record<string, string> = { GET: 'get', POST: 'post', PUT: 'put', PATCH: 'put', DELETE: 'delete' }
</script>

<span class={COLORS[method.toUpperCase()]}>{method}</span>

<style>
  /* Jamais tronquée : dans un onglet étroit, c'est le nom qui cède. */
  span { flex: none; font: 600 var(--t1)/1 var(--mono); letter-spacing: .02em }
  .get { color: var(--get) }
  .post { color: var(--post) }
  .put { color: var(--put) }
  .delete { color: var(--delete) }
</style>
