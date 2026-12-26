<script lang="ts">
  import type { Snippet } from 'svelte'
  import { focusDocument } from '../lib/focus'
  import type { IconName } from '../lib/icons'
  import { useWorkspace } from '../lib/state/context'
  import Icon from './Icon.svelte'

  type Props = {
    /** Écrit en tête. Sans lui, `label` nomme le dialogue, et le contenu tient tout le cadre. */
    title?: string
    icon?: IconName
    label?: string
    describedby?: string
    /** Demande une réponse à un avertissement. */
    alert?: boolean
    /** `tall` : des rubriques, `large` : une liste à lire ; leur hauteur ne suit pas le contenu. */
    size?: 'wide' | 'tall' | 'large'
    /** Sous la ligne d'adresse, que la question laisse lire. */
    low?: boolean
    onclose: () => void
    /** Entrée dans un champ, ou bouton `submit` du pied. */
    onsubmit?: () => unknown
    children: Snippet
    footer?: Snippet
  }
  let { title, icon, label, describedby, alert = false, size, low = false, onclose, onsubmit, children, footer }: Props = $props()
  const id = $props.id()

  /** La page entière est inerte sous ce dialogue, sa région d'annonces comprise : il porte la sienne, vide au départ. */
  const { dialogs } = useWorkspace()
  const before = dialogs.announcement
  const said = $derived(dialogs.announcement === before ? '' : dialogs.announcement.text)

  /** Fermé par nous et non par le navigateur : lui rend le focus au champ d'avant, mais les frappes n'y arrivent plus. */
  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return
    event.preventDefault()
    onclose()
  }
  /** Où l'appui a commencé : une sélection tirée hors du cadre finit en clic sur le fond. */
  let pressed: EventTarget | null = null

  function show(dialog: HTMLDialogElement) {
    const before = document.activeElement as HTMLElement | null
    dialog.showModal()
    const first = dialog.querySelector<HTMLElement>('[data-first]') ?? dialog.querySelector<HTMLElement>('[role=tab][aria-selected=true]')
    first?.focus()
    // Rien n'avait le focus : ouvert dès le démarrage, par exemple.
    return () => (before === document.body ? focusDocument() : before?.isConnected && before.focus())
  }
</script>

{#snippet frame()}
  <h2 id="{id}-title">{#if icon}<Icon name={icon} />{/if}{title}</h2>
  <div class="content">{@render children()}</div>
  {#if footer}<div class="foot">{@render footer()}</div>{/if}
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (un clic sur le fond ferme, comme Échap) -->
<dialog
  {@attach show}
  {onkeydown}
  class={[size, { low }]}
  role={alert ? 'alertdialog' : undefined}
  aria-label={label}
  aria-labelledby={title ? `${id}-title` : undefined}
  aria-describedby={describedby}
  {onclose}
  onpointerdown={(event) => (pressed = event.target)}
  onclick={(event) => event.target === event.currentTarget && pressed === event.currentTarget && onclose()}
>
  {#if onsubmit}
    <form
      onsubmit={(event) => {
        event.preventDefault()
        void onsubmit()
      }}
    >
      {@render frame()}
    </form>
  {:else if title}{@render frame()}{:else}{@render children()}{/if}
  <div class="sr" aria-live="polite">{said}</div>
</dialog>

<style>
  dialog[open] { --top: min(92px, 10.3vh); top: var(--top); display: flex; flex-direction: column; width: min(480px, calc(100% - 48px)); max-height: calc(100% - 2 * var(--top)); margin: 0 auto; padding: 0; overflow: hidden; color: var(--text); background: var(--bg3); border: 1px solid var(--edge-strong); border-radius: var(--r3); box-shadow: var(--shadow) }
  dialog.low { --top: min(140px, 16vh) }
  dialog.wide { width: min(620px, calc(100% - 48px)) }
  dialog.tall { --top: min(92px, 7vh); width: min(780px, calc(100% - 48px)); height: 660px }
  dialog.large { --top: min(64px, 7vh); width: min(1040px, calc(100% - 48px)); height: 740px }
  dialog::backdrop { background: var(--veil) }
  /* Titre et boutons restent à l'écran : c'est le milieu qui défile dans une petite fenêtre. */
  form { display: flex; flex-direction: column; flex: 0 1 auto; min-height: 0 }
  .tall > form, .large > form { flex: 1 }
  h2 { flex: none; display: flex; align-items: center; gap: 8px; padding: var(--s5) var(--s5) 6px; font-size: var(--t4); overflow-wrap: anywhere }
  h2 :global(svg) { color: var(--env-text) }
  /* Deux pixels en haut et en bas : le cadre du focus n'est pas coupé. */
  .content { flex: 0 1 auto; min-height: 0; overflow: auto; padding: 2px var(--s5) }
  .tall .content, .large .content { flex: 1; display: flex; flex-direction: column }
  .foot { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: var(--s3); justify-content: flex-end; padding: 14px var(--s5) var(--s5) }
  .foot :global(button) { height: 30px }
  /* Toujours montrer quel bouton répond à Entrée, même si le dialogue a été ouvert à la souris. */
  .foot :global(button:focus) { outline: 2px solid var(--focus); outline-offset: 2px }
</style>
