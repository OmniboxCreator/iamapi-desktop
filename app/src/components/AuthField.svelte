<script lang="ts">
  import type { Snippet } from 'svelte'
  import type { Failure } from '../lib/api'
  import { failureText } from '../lib/i18n.svelte'
  import { authFieldId, issuesAt } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import Issues from './Issues.svelte'
  import SecretField from './SecretField.svelte'
  import VariableField from './VariableField.svelte'

  type Props = {
    doc: OpenDocument
    /** Pointeur de l'objet que le formulaire remplit. */
    base: string
    /** Chemin du champ dans cet objet : `credentials/clientId`. */
    name: string
    label: string
    value: string
    onchange: (text: string) => void
    /** Champ secret : nom de la variable à créer, et de quoi écrire sa référence au retour du coffre. */
    secret?: { name: string; place: (reference: string) => boolean; isWanted: () => boolean }
    placeholder?: string
    note?: string
    /** Refus de la dernière demande de jeton, s'il vise ce champ. */
    failure?: Failure | null
    /** À côté du champ : « Choisir… ». */
    action?: Snippet
  }
  /** Une ligne de formulaire, authentification ou réglage d'une collection : son nom, son champ, ce qui ne va pas. */
  let { doc, base, name, label, value, onchange, secret, placeholder, note, failure = null, action }: Props = $props()
  const ws = useWorkspace()
  const id = $derived(authFieldId(name))
  const field = $derived(`${base}/${name}`)
  const refused = $derived(failure?.field === field ? failure : null)
  const issues = $derived(issuesAt(doc.issues, field))
  const invalid = $derived(refused !== null || issues.length > 0)
  const describedby = $derived([refused && `${id}-failure`, issues.length && `${id}-issues`, note && `${id}-note`].filter(Boolean).join(' ') || undefined)
</script>

<dt><label for={id}>{label}</label></dt>
<dd>
  <div class="row">
    <div class="box">
      {#if secret}
        <SecretField {id} {doc} {label} {field} name={secret.name} {value} {onchange} {invalid} {describedby} place={secret.place} isWanted={secret.isWanted} />
      {:else}
        <VariableField {id} {label} variables={ws.contexts.of(doc.id).variables} {value} {placeholder} {invalid} {describedby} {onchange} />
      {/if}
    </div>
    {@render action?.()}
  </div>
  {#if refused}<p class="note bad" id="{id}-failure" role="alert">{failureText(refused)}</p>{/if}
  {#if note}<p class="note" id="{id}-note">{note}</p>{/if}
  <Issues {issues} place={base} id="{id}-issues" />
</dd>

<style>
  .row { display: flex; align-items: center; gap: var(--s3); line-height: 1.4 }
  .box { flex: 1; min-width: 0 }
  .note { margin-top: 4px; line-height: 1.4 }
</style>
