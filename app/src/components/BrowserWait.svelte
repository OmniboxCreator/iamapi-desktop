<script lang="ts">
  import type { SendId } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import Button from './Button.svelte'

  /** Le navigateur du système attend l'accord de l'utilisateur. Il ne s'ouvre pas toujours : l'adresse se copie. L'appelant porte le titre. */
  let { send }: { send: SendId } = $props()
  const ws = useWorkspace()

  async function copy() {
    // Par Rust : cette adresse porte de quoi répondre à la place de l'utilisateur.
    if ((await ws.attempt(ws.api.authorizationCopy({ send }).then(() => true))) !== null) ws.say('ui.request.address_copied')
  }
</script>

<div class="wait">
  <p>{t('ui.token.browser_text')}</p>
  <p class="other"><span>{t('ui.token.browser_closed')}</span><Button icon="copy" onclick={copy}>{t('ui.token.copy_address')}</Button></p>
</div>

<style>
  .wait { display: grid; gap: 4px; color: var(--text2); line-height: 1.4 }
  .other { display: flex; flex-wrap: wrap; align-items: center; gap: 4px var(--s3); margin-top: 4px }
</style>
