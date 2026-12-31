// Questions posées à l'utilisateur, et messages brefs. Une seule question à la fois.

import { t } from '../i18n.svelte'
import type { IconName } from '../icons'

export type Choice<Id extends string = string> = { id: Id; label: string; style?: 'strong' | 'quiet'; keys?: Array<string> }
export type Question = {
  title: string
  /** Avertissement : ce que la question a de grave, en icône. */
  warning?: IconName
  /** Ce sur quoi porte la question : adresse, nom. */
  subject?: string
  text?: string
  choices: Array<Choice>
  /** Choix qui répond à Entrée. */
  initial: string
  /** `check` : ce qui ne va pas dans la réponse, à dire à son champ ; vide si elle convient. */
  input?: { label: string; value: string; check: (text: string) => string }
  /** Case à cocher, en plus du choix. */
  option?: string
}
export type Answer<Id extends string = string> = { choice: Id; text: string; isChecked: boolean }

export const cancelChoice = () => ({ id: 'cancel' as const, label: t('ui.action.cancel'), keys: ['Escape'] })

const MESSAGE_MS = 3500
/** Une réussite s'écrit sans point, un échec avec. */
const sentences = (texts: Array<string>) => texts.map((text) => (/[.!?…]$/.test(text) ? text : `${text}.`)).join(' ')

export class Dialogs {
  question = $state.raw<Question | null>(null)
  /** `isFailure` : reste jusqu'au message suivant ou à sa fermeture. */
  message = $state.raw<{ text: string; isFailure: boolean } | null>(null)
  /** Pour les lecteurs d'écran seulement. Un objet neuf à chaque annonce : un dialogue reconnaît celles d'avant son ouverture. */
  announcement = $state.raw({ text: '' })
  #answer: (answer: Answer | null) => void = () => {}
  #asked: Promise<Answer | null> = Promise.resolve(null)
  #clearing: ReturnType<typeof setTimeout> | undefined

  /** `null` : refermée sans choix, ou une autre question est déjà posée. */
  async ask<Id extends string>(question: Omit<Question, 'choices' | 'input' | 'option'> & { choices: Array<Choice<Id>> }): Promise<Id | null> {
    return ((await this.askMore(question))?.choice ?? null) as Id | null
  }

  /** Texte accepté par `check`. `null` : renoncé. */
  async askText(question: Question & { input: object }): Promise<string | null> {
    const answer = await this.askMore(question)
    return answer?.choice === question.initial ? answer.text.trim() : null
  }

  askMore(question: Question): Promise<Answer | null> {
    if (this.question) return Promise.resolve(null)
    this.question = question
    return (this.#asked = new Promise((answer) => (this.#answer = answer)))
  }

  /** Valeur d'une variable `{{?…}}`. Peut arriver pendant un envoi, sans geste de l'utilisateur : attend la fin de la question déjà posée. `null` : renoncé. */
  async askValue(name: string, subject = ''): Promise<string | null> {
    while (this.question) await this.#asked
    const answer = await this.askMore({
      title: t('ui.send.prompt'),
      subject,
      text: t('ui.send.prompt_help'),
      input: { label: name.slice(1), value: '', check: (text) => text ? '' : t('ui.secret.empty') },
      choices: [cancelChoice(), { id: 'continue', label: t('ui.send.continue'), style: 'strong' }],
      initial: 'continue',
    })
    return answer?.choice === 'continue' ? answer.text : null
  }

  answer(choice: string | null, text = '', isChecked = false) {
    if (!this.question) return
    this.question = null
    this.#answer(choice === null ? null : { choice, text, isChecked })
  }

  /** Message bref dans la barre d'état. `lost` : ce que le même geste a abandonné. Couvert aussitôt, il ne se lirait pas : un seul message porte tout, et reste. Le résultat du geste d'abord, court : la barre coupe la fin. */
  say(text: string, lost: Array<string> = []) {
    if (lost.length) return this.fail(text, lost)
    this.#show({ text, isFailure: false })
    this.#clearing = setTimeout(() => (this.message = null), MESSAGE_MS)
  }

  /** Échec d'une commande : le lire peut prendre du temps, et rien d'autre ne le redirait. */
  fail(text: string, lost: Array<string> = []) {
    this.#show({ text: lost.length ? sentences([text, ...lost]) : text, isFailure: true })
  }

  dismiss() {
    clearTimeout(this.#clearing)
    this.message = null
  }

  #show(message: { text: string; isFailure: boolean }) {
    this.dismiss()
    this.message = message
    this.announce(message.text)
  }

  announce(text: string) {
    // Deux annonces identiques de suite ne seraient lues qu'une fois.
    this.announcement = { text: this.announcement.text === text ? `${text}\u00a0` : text }
  }
}
