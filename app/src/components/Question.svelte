<script lang="ts">
  import { tick, untrack } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { Question } from '../lib/state/dialogs.svelte'
  import Button from './Button.svelte'
  import Dialog from './Dialog.svelte'
  import Keys from './Keys.svelte'
  import NameField from './NameField.svelte'

  let { question }: { question: Question } = $props()
  const { dialogs } = useWorkspace()
  let text = $state(untrack(() => question.input?.value ?? ''))
  let isChecked = $state(false)
  let failure = $state('')
  /** Refusée, la réponse reste à l'écran avec sa raison. */
  async function answer(choice: string) {
    const refusal = choice === question.initial ? question.input?.check(text.trim()) : ''
    if (!refusal) return dialogs.answer(choice, text, isChecked)
    // Vidée d'abord : la même raison deux fois de suite se relit.
    failure = ''
    await tick()
    failure = refusal
  }
</script>

<Dialog low title={question.title} icon={question.warning} describedby={question.subject || question.text ? 'question-text' : undefined} alert={question.warning !== undefined} onclose={() => dialogs.answer(null)} onsubmit={() => answer(question.initial)}>
  <div id="question-text">
    {#if question.subject}<p class="subject mono">{question.subject}</p>{/if}
    {#if question.text}<p>{question.text}</p>{/if}
  </div>
  {#if question.input}<NameField id="question-input" label={question.input.label} bind:value={text} {failure} />{/if}
  {#if question.option}<label class="option"><input type="checkbox" bind:checked={isChecked} />{question.option}</label>{/if}
  {#snippet footer()}
    {#each question.choices as choice (choice.id)}
      <Button variant={choice.style ?? 'plain'} data-first={!question.input && choice.id === question.initial ? '' : undefined} onclick={() => answer(choice.id)}>
        {choice.label}
        {#if choice.keys}<span class="keys">{#each choice.keys as key, i (key)}{#if i} {t('ui.key.then')} {/if}<Keys keys={[key]} />{/each}</span>{/if}
      </Button>
    {/each}
  {/snippet}
</Dialog>

<style>
  p { color: var(--text2); overflow-wrap: anywhere }
  /* Une ligne par requête qui partirait. */
  .subject { white-space: pre-line; margin: 10px 0; padding: 8px 10px; background: var(--bg2); color: var(--text); font-size: var(--t2); border-left: 3px solid var(--env-line) }
  .option { display: flex; align-items: center; gap: var(--s3); min-height: 24px; margin-top: var(--s4); cursor: pointer }
  .keys { display: inline-flex; align-items: center; gap: 4px; font-weight: 400 }
</style>
