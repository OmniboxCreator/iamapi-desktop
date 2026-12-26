<script lang="ts">
  import type { Variable } from '../lib/api'
  import { pieces } from '../lib/template'

  type Props = {
    value: string
    label: string
    /** `null` : pas encore lues, rien n'est signalé comme manquant. */
    variables: ReadonlyMap<string, Variable> | null
    onchange: (value: string) => void
    placeholder?: string
    id?: string
    /** Saisie d'un secret : ni calque ni texte lisible. */
    concealed?: boolean
    /** Textes courants à proposer : `header-name`, `header-value:<nom>`, `content-type`. `none` : ce champ ne rend pas les `{{…}}`. */
    suggest?: string
    /** Ligne désactivée d'un tableau. */
    isOff?: boolean
    /** Trop long, il montre sa fin tant que l'on n'y tape pas : d'un chemin, c'est le nom du fichier qui compte. */
    isTail?: boolean
    describedby?: string
    invalid?: boolean
    onblur?: () => void
    onenter?: () => void
    onpaste?: (event: ClipboardEvent) => void
  }
  let { value, label, variables, onchange, placeholder, id, concealed = false, suggest, isOff = false, isTail = false, describedby, invalid = false, onblur, onenter, onpaste }: Props = $props()
  let scrolled = $state(0)
  /** Absent une fois le champ parti : une image prévue avant peut encore le demander. */
  let input: HTMLInputElement | null = null
  const showTail = () => {
    if (isTail && input && document.activeElement !== input) input.scrollLeft = input.scrollWidth
  }
  $effect(() => {
    void value
    showTail()
  })
  /** Une colonne qui apparaît resserre le champ après coup. */
  function followWidth(node: HTMLElement) {
    if (!isTail) return
    const observer = new ResizeObserver(showTail)
    observer.observe(node)
    return () => observer.disconnect()
  }

  const isMissing = (name: string) => variables !== null && (variables.get(name)?.missing ?? true)
</script>

<!-- Le calque coloré est sous un champ au texte transparent : la saisie reste celle du système. La liste de complétion et
     ses attributs sont l'affaire de `state/completer`. -->
<span class={['field variable-field', { off: isOff, shifted: scrolled > 0, tail: isTail }]}>
  {#if !concealed}
    <span class="layer" aria-hidden="true"><span class="text" style:transform="translateX({-scrolled}px)">{#each pieces(value) as piece, i (i)}{#if piece.name === null}{piece.text}{:else}<span class={['variable', { missing: isMissing(piece.name) }]} data-variable={piece.name}>{piece.text}</span>{/if}{/each}</span></span>
  {/if}
  <input
    bind:this={input}
    {id}
    type={concealed ? 'password' : 'text'}
    class={{ clear: !concealed }}
    {value}
    {placeholder}
    role={concealed ? undefined : 'combobox'}
    aria-expanded={concealed ? undefined : false}
    aria-autocomplete={concealed ? undefined : 'list'}
    data-suggest={suggest}
    aria-label={label}
    aria-describedby={describedby}
    aria-invalid={invalid || undefined}
    spellcheck="false"
    autocomplete="off"
    oninput={(event) => onchange(event.currentTarget.value)}
    onscroll={(event) => (scrolled = event.currentTarget.scrollLeft)}
    onkeydown={(event) => event.key === 'Enter' && !event.ctrlKey && onenter?.()}
    onblur={() => {
      onblur?.()
      // Le navigateur vient de ramener le champ à son début.
      requestAnimationFrame(showTail)
    }}
    {onpaste}
    {@attach followWidth}
  />
</span>

<style>
  .field { position: relative; display: block; flex: 1; min-width: 0; height: 100%; font: var(--t3)/1 var(--mono); font-variant-ligatures: none }
  .layer, input { display: flex; align-items: center; width: 100%; height: 100%; padding: 0 10px; font: inherit; font-variant-ligatures: none; white-space: pre; border: 0 }
  .layer { position: absolute; inset: 0; overflow: hidden }
  .text { line-height: 1.4 }
  /* Coupé, le texte le montre : par la fin, ou par le début d'un chemin dont on voit la fin. Pas pendant la frappe, où il défile. */
  .field:not(:focus-within, .shifted) .text { overflow: hidden; text-overflow: ellipsis }
  .tail.shifted:not(:focus-within) .layer { mask-image: linear-gradient(to right, transparent 4px, #000 34px) }
  input { position: relative; background: none }
  .clear { color: transparent; caret-color: var(--text) }
  .off .layer { color: var(--text3); text-decoration: line-through }
  @media (forced-colors: active) { .clear { color: FieldText } .layer { visibility: hidden } }
</style>
