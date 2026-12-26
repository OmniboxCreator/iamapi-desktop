<script lang="ts">
  import Button from '../components/Button.svelte'
  import CodeEditor from '../components/CodeEditor.svelte'
  import Icon from '../components/Icon.svelte'
  import type { Failure } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { faultOf } from '../lib/fault'
  import { failureText, t } from '../lib/i18n.svelte'
  import { saveActive } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc, onposition }: { doc: OpenDocument; onposition: (line: number, column: number) => void } = $props()
  const ws = useWorkspace()
  let editor: ReturnType<typeof CodeEditor> | undefined = $state()
  let failure = $state.raw<Failure | null>(null)
  /** Ce que le cœur dit du texte à l'écran passe avant l'erreur d'un geste, qu'une frappe a pu corriger. */
  const known = $derived(doc.issues.find((issue) => faultOf(issue)) ?? failure)
  /** Toute la ligne : ce que l'analyseur YAML refuse y commence souvent plus tôt que là où il s'arrête. */
  const fault = $derived(faultOf(known, false))
  const START = { line: 1, column: null }

  /** Ouvre le texte brut, secrets écrits en clair compris : geste explicite. */
  async function openText() {
    const reason = doc.content.type === 'unreadable' ? doc.content.failure : null
    const received = await ws.attempt(ws.api.docAsText({ doc: doc.id }))
    if (!received) return
    ws.documents.receive(received)
    failure = reason
    requestAnimationFrame(() => editor?.goTo(faultOf(reason, false) ?? START))
  }

  async function openForm() {
    await ws.documents.flush(doc.id).catch(() => {})
    try {
      ws.documents.receive(await ws.api.docAsForm({ doc: doc.id }))
      void ws.contexts.refresh(doc)
    } catch (reason) {
      failure = failureOf(reason)
      editor?.goTo(faultOf(failure, false) ?? START)
    }
  }
</script>

<section class="pane" aria-label={t('ui.text.label', { name: doc.name })} data-zone="request">
  {#if doc.content.type === 'unreadable' || doc.misshapen}
    <div class="broken">
      <div>
        <h2>{t('ui.text.unreadable', { name: doc.name })}</h2>
        <p>{doc.content.type === 'unreadable' ? failureText(doc.content.failure) : t('ui.text.misshapen', { field: doc.misshapen ?? '' })}</p>
        <p>{t('ui.text.untouched')}</p>
      </div>
      <p><Button variant="strong" onclick={openText}>{t('ui.text.open')}</Button></p>
    </div>
  {:else if doc.content.type === 'text'}
    <div class="tools">
      <span>{t('ui.text.title')}</span>
      {#if known}<button type="button" class="bad fault" id="text-fault" onclick={() => editor?.goTo(fault ?? START)}><Icon name="alert" />{failureText(known)}</button>{/if}
      <span class="push"></span>
      <Button variant="quiet" onclick={openForm}>{t('ui.text.form')}</Button>
      {#if doc.isModified}<Button variant="quiet" icon="save" shortcut="save" onclick={() => saveActive(ws)}>{t('ui.action.save')}</Button>{/if}
    </div>
    <div class="scroll">
      <CodeEditor bind:this={editor} text={doc.content.text} label={t('ui.text.label', { name: doc.name })} language="text" variables={null} memory="{doc.id} text" {fault} faultId="text-fault" onchange={(text) => ws.documents.edit(doc, { type: 'text', text })} {onposition} />
    </div>
  {/if}
</section>

<style>
  .pane { flex: 1; border-top: 1px solid var(--edge) }
  .broken { padding: var(--s6) 24px; display: grid; gap: var(--s5); max-width: 680px }
  h2 { font-size: var(--t5); line-height: 1.25 }
  p { margin-top: 6px; color: var(--text2) }
  .fault { display: flex; align-items: center; gap: 6px; min-width: 0; margin-left: var(--s4); overflow: hidden; text-overflow: ellipsis; text-decoration: underline; text-underline-offset: 3px }
</style>
