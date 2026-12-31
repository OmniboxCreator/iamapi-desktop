<script lang="ts">
  import type { FileVariable, Variable } from '../lib/api'
  import { hasText, type Key, t } from '../lib/i18n.svelte'
  import { targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { storeClearValue, variantName } from '../lib/state/environments'
  import { asSecret, chooseVariant, chosenVariant, maskOf, textOf, typeOf, variantsOf, withText } from '../lib/variables'
  import Button from './Button.svelte'
  import ClearValue from './ClearValue.svelte'
  import Icon from './Icon.svelte'
  import SecretValue from './SecretValue.svelte'
  import VariableField from './VariableField.svelte'

  type Props = {
    doc: OpenDocument
    variable: FileVariable
    label: string
    /** Reçoit la variable entière : son type, ses autres variantes et ses champs inconnus restent. */
    onchange: (variable: FileVariable) => void
    /** Repère de sa ligne : la valeur qui attend le coffre s'y retrouve. */
    spot?: string
  }
  /** Valeur d'une variable secrète, typée ou en variantes. */
  let { doc, variable, label, onchange, spot }: Props = $props()
  const ws = useWorkspace()
  const variables = $derived(ws.contexts.of(doc.id).variables)
  const name = $derived(String(variable.name ?? ''))
  const mask = $derived(maskOf(variable.value))
  const type = $derived(typeOf(variable))
  const typeLabel = $derived(hasText(`ui.type.${type}`) ? t(`ui.type.${type}` as Key) : type)
  const variants = $derived(variantsOf(variable))

  /** Ce que Rust en dit. Une autre origine : un niveau plus fort la remplace, et c'est sa valeur à lui qui se lirait. */
  const listed = $derived(variables?.get(name))
  const isOwn = $derived(Boolean(listed?.secret) && listed?.origin.path === null && listed.origin.level !== 'session')
  const own = $derived<Variable>(
    listed && isOwn ? listed : { name, value: null, written: null, secret: true, missing: true, origin: { level: doc.kind, name: '', path: null }, shadows: [] },
  )
  const reason = $derived.by(() => {
    // Pas encore lue : ni « sans valeur », ni rien d'autre qui serait faux.
    if (!variables) return ws.contexts.of(doc.id).unread ? t('ui.variables.unread') : ''
    if (!name) return t('ui.variables.name_first')
    if (isOwn) return undefined
    // Son nom vient de changer : le cœur ne l'a pas encore relue, et sait où est sa valeur.
    if (!listed && variable.disabled !== true) return ''
    return listed ? t('ui.variables.replaced_by', { place: targetName(ws, listed.origin) }) : undefined
  })

  function showVariants(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.variables.variants', { name }),
      items: variants.map((variant, i) => ({ id: String(i), label: variantName(variable, i), checked: i === chosenVariant(variable), hint: textOf({ value: variant.value as FileVariable['value'] }) })),
      pick: (id) => onchange(chooseVariant(variable, Number(id))),
    })
  }
</script>

{#if variable.secret && mask}
  <ClearValue {doc} {mask} {label} onstore={() => storeClearValue(ws, doc, variable, mask)} onreplace={() => onchange(asSecret(variable))} />
{:else if variable.secret}
  <div class="held">{#key `${spot} ${name}`}<SecretValue {doc} variable={own} {reason} {spot} isBare />{/key}</div>
{:else}
  <span class="typed">
    {#if variants.length}
      <span class="variant"><Button variant="quiet" aria-haspopup="menu" aria-label={t('ui.variables.variant', { name, title: variantName(variable, chosenVariant(variable)) })} onclick={showVariants}>{variantName(variable, chosenVariant(variable))}<Icon name="down" /></Button></span>
    {/if}
    <VariableField value={textOf(variable)} {label} {variables} isOff={variable.disabled === true} onchange={(text) => onchange(withText(variable, text))} />
    {#if type && type !== 'string'}<span class="type">{typeLabel}</span>{/if}
  </span>
{/if}

<style>
  /* La cellule tient déjà lieu de cadre ; celui de la saisie reste. */
  .held :global(.box.fixed) { height: 29px; border: 0; background: none }
  .typed { display: flex; align-items: center; height: 29px }
  .variant { flex: none; padding-left: 4px }
  .variant :global(button) { height: 22px; padding: 0 4px 0 6px; background: var(--bg4); color: var(--text) }
  .type { flex: none; padding: 0 10px; color: var(--text3); font-size: var(--t2) }
</style>
