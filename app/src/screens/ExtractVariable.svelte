<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Choices from '../components/Choices.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import type { VariableTarget } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import type { Selected } from '../lib/caret'
  import { failureText, t } from '../lib/i18n.svelte'
  import type { IconName } from '../lib/icons'
  import { saveVariable, targetFor, targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { levelsOf, nameRefusal } from '../lib/state/naming'
  import { placeholders } from '../lib/template'

  /** Donne un nom à un passage : la valeur va au niveau choisi, et `{{nom}}` la remplace dans le champ. */
  let props: { doc: OpenDocument; selected: Selected } = $props()
  // Retenus : refermer ce dialogue vide la demande, et la référence s'écrit après.
  const { doc, selected } = untrack(() => props)
  const ws = useWorkspace()
  const levels = untrack(() => levelsOf(ws, doc))
  let target = $state<VariableTarget>(untrack(() => { const usual = targetFor(ws, doc, null); return levels.includes(usual) ? usual : (levels[0] ?? null) }))
  let name = $state('')
  let isSecret = $state(false)
  let failure = $state('')
  let isSaving = false
  /** Dans le coffre, une valeur est littérale : ses `{{…}}` ne seraient plus remplacés. */
  const cites = $derived(placeholders(selected.text).length > 0)
  const place = $derived(targetName(ws, target))
  const close = () => (ws.naming = null)
  const iconOf = (level: VariableTarget): IconName => (level === null ? 'note' : level === '' ? 'collection' : level.startsWith('environments/') ? ws.look.icon : 'folder')
  const nameOf = (level: VariableTarget) => targetName(ws, level).replace(/^./, (first) => first.toUpperCase())

  async function submit() {
    if (isSaving) return
    isSaving = true
    failure = ''
    const chosen = name.trim()
    try {
      failure = await nameRefusal(ws, doc, chosen)
      if (!failure) await saveVariable(ws, doc, { target, name: chosen, value: selected.text, secret: isSecret, field: null })
    } catch (reason) {
      failure = failureText(failureOf(reason))
    } finally {
      isSaving = false
    }
    if (failure) return document.getElementById('extract-name')?.focus()
    close()
    // Le dialogue refermé rend d'abord le focus au champ.
    await tick()
    if (selected.replace(`{{${chosen}}}`)) ws.say('ui.extract.done', { name: chosen, place })
    else ws.dialogs.fail(t('ui.extract.apart', { name: chosen, place }))
  }
</script>

<Dialog title={t('ui.extract.title')} icon="tag" onclose={close} onsubmit={submit}>
  <p class="subject mono">{selected.text}</p>
  <label for="extract-name">{t('ui.table.name')}</label>
  <div class="box"><input id="extract-name" class="mono" data-first bind:value={name} autocomplete="off" spellcheck="false" aria-invalid={failure !== '' || undefined} aria-describedby={failure ? 'extract-failure' : undefined} /></div>
  {#if failure}<p class="note bad" id="extract-failure" role="alert"><Icon name="alert" /><span>{failure}</span></p>{/if}
  <div class="where"><Choices label={t('ui.extract.where')} items={levels.map((level) => ({ id: level, label: nameOf(level), icon: iconOf(level) }))} value={target} onchange={(level) => (target = level)} /></div>
  <label class="option"><input type="checkbox" bind:checked={isSecret} disabled={cites} />{t('ui.missing.is_secret')}</label>
  <p class="note"><Icon name={isSecret ? 'lock' : 'arrow'} /><span>{cites ? t('ui.extract.cites') : isSecret ? t('ui.secret.where', { place }) : target === null ? t('ui.variables.in_draft', { place }) : t('ui.missing.in_file', { place })}</span></p>
  {#snippet footer()}
    <Button onclick={close}>{t('ui.action.cancel')}<Keys keys={['Escape']} /></Button>
    <Button type="submit" variant="strong">{t('ui.extract.do')}<Keys keys={['Enter']} /></Button>
  {/snippet}
</Dialog>

<style>
  label[for] { display: block; margin-bottom: 6px; color: var(--text2) }
  .subject { max-height: 84px; margin-bottom: var(--s4); padding: 8px 10px; overflow: auto; background: var(--bg2); font-size: var(--t2); line-height: 1.5; white-space: pre-wrap; overflow-wrap: anywhere; border-left: 3px solid var(--env-line) }
  .where { margin-top: var(--s4) }
  .option { display: flex; align-items: center; gap: var(--s3); min-height: 24px; margin-top: var(--s4); cursor: pointer }
</style>
