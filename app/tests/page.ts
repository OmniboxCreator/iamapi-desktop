// Page commune aux parcours : toute erreur, tout refus de la CSP et toute sortie vers le réseau font échouer le test.

import { type Locator, type Page, test as base } from '@playwright/test'

export { expect } from '@playwright/test'

export const test = base.extend<{ app: App }>({
  app: async ({ page, baseURL }, use) => {
    const problems: Array<string> = []
    page.on('pageerror', (error) => problems.push(`erreur : ${error.message}`))
    page.on('console', (message) => message.type() === 'error' && problems.push(`console : ${message.text()}`))
    page.on('request', (request) => !request.url().startsWith(baseURL!) && !/^(data|blob):/.test(request.url()) && problems.push(`réseau : ${request.url()}`))
    page.on('websocket', (socket) => problems.push(`réseau : ${socket.url()}`))
    await page.addInitScript(() =>
      document.addEventListener('securitypolicyviolation', (event) => console.error(`CSP ${event.violatedDirective} ${event.blockedURI} ${event.sample}`)),
    )
    await page.addInitScript(watchFocus)
    const app = new App(page)
    await use(app)
    base.expect(problems.filter((problem) => !app.expected?.test(problem))).toEqual([])
  },
})

/** Après un geste, le focus ne doit jamais tomber sur la page : au clavier, on perdrait sa place. */
function watchFocus() {
  let pointed = 0
  const isLost = () => document.activeElement === document.body
  addEventListener('pointerdown', () => pointed++, { capture: true })
  for (const name of ['keydown', 'click'] as const)
    addEventListener(
      name,
      (event) => {
        const [before, element] = [pointed, document.activeElement]
        if (isLost()) return
        const gesture = `${name} ${(event as KeyboardEvent).key ?? ''} sur ${element?.outerHTML.slice(0, 120)}`
        setTimeout(() => isLost() && before === pointed && console.error(`focus perdu : ${gesture}`), 350)
      },
      { capture: true },
    )
}

export class App {
  readonly page: Page
  /** Erreur que le test provoque exprès. */
  expected: RegExp | null = null
  constructor(page: Page) {
    this.page = page
  }

  /** Chaque commande du faux cœur prend 20 ms : une réponse immédiate cacherait les courses. */
  async open(query = '') {
    await this.page.goto(`./?latency=${process.env.LATENCE ?? 20}&${query}`)
    await this.page.getByRole('contentinfo').waitFor()
    // Ouvert en entier : arbre lu et requête active affichée.
    if (!/scenario=(first|tree|misshapen|unreachable|absent|files)|count=/.test(query)) await this.page.locator('.cm-line').first().waitFor()
  }

  get address() {
    return this.page.locator('[data-zone=address] input')
  }
  get status() {
    return this.page.locator('[data-zone=response] .code')
  }
  /** Ce que l'application annonce aux lecteurs d'écran : dans le dialogue du dessus, s'il y en a un. */
  get said() {
    return this.page.locator('.sr[aria-live=polite]').last()
  }
  get question() {
    return this.page.locator('dialog[open]')
  }
  tab = (name: string | RegExp) => this.page.getByRole('tablist', { name: 'Requêtes ouvertes' }).getByRole('tab', { name })
  row = (name: string) => this.page.getByRole('treeitem', { name })
  requestTab = (name: string) => this.page.getByRole('tablist', { name: 'Requête', exact: true }).getByRole('tab', { name })
  responseTab = (name: string) => this.page.getByRole('tablist', { name: 'Réponse', exact: true }).getByRole('tab', { name })
  /** Où est le focus : nom accessible approché, ou BODY. */
  focused = () =>
    this.page.evaluate(() => {
      const element = document.activeElement
      if (!element || element === document.body) return 'BODY'
      return element.getAttribute('aria-label') ?? (element.id || element.textContent?.trim().replace(/\s+/g, ' ').slice(0, 60)) ?? element.tagName
    })
  /** Vrai si un clic au milieu de l'élément l'atteint : ni coupé, ni couvert, ni hors de la fenêtre. */
  isReachable = (target: Locator) =>
    target.evaluate((element) => {
      const { left, top, right, bottom } = element.getBoundingClientRect()
      const hit = document.elementFromPoint((left + right) / 2, (top + bottom) / 2)
      return element.contains(hit) && left >= 0 && right <= innerWidth + 1 && top >= 0 && bottom <= innerHeight + 1
    })
  clipboard = () => this.page.evaluate(() => navigator.clipboard.readText())
  press = async (...keys: Array<string>) => {
    for (const key of keys) await this.page.keyboard.press(key)
  }
  type = (text: string) => this.page.keyboard.type(text)

  /** Un `git pull` change « Créer un client » sur le disque. */
  pull = (change: { http?: object; runtime?: object }) =>
    this.page.evaluate((detail) => void dispatchEvent(new CustomEvent('fake-pull', { detail })), { path: 'Clients/Créer un client.yml', ...change })

  async environment(name: string) {
    await this.press('Control+e')
    await this.page.getByRole('menuitemradio', { name }).click()
    await this.page.getByRole('button', { name: `Environnement ${name}, changer` }).first().waitFor()
  }

  /**
   * Plus longue tâche du fil principal pendant `action`, en ms. 0 : aucune de plus de 50 ms. Meilleur de trois essais :
   * un vrai blocage revient à chaque fois, une machine partagée avec d'autres compilations ne gêne que par moments.
   */
  async longestTask(action: () => Promise<void>): Promise<number> {
    await this.page.evaluate(() => {
      const watch = globalThis as unknown as { longest: number }
      watch.longest = 0
      new PerformanceObserver((list) => {
        for (const entry of list.getEntries()) watch.longest = Math.max(watch.longest, entry.duration)
      }).observe({ type: 'longtask' })
    })
    const longest = () => this.page.evaluate(() => (globalThis as unknown as { longest: number }).longest)
    // Preuve que la mesure voit un blocage, avant de s'y fier.
    await this.page.evaluate(() =>
      setTimeout(() => {
        for (const end = performance.now() + 60; performance.now() < end; );
      }),
    )
    await this.page.waitForTimeout(200)
    if ((await longest()) < 60) throw new Error('la mesure des blocages ne fonctionne pas')
    let best = Infinity
    for (let i = 0; i < 3 && best > 0; i++) {
      await this.page.evaluate(() => ((globalThis as unknown as { longest: number }).longest = 0))
      await action()
      await this.page.waitForTimeout(100)
      best = Math.min(best, await longest())
    }
    return best
  }

  /** Parcourt tout un volet en `steps` sauts francs, un par image. */
  async scrollThrough(pane: Locator, steps: number) {
    await pane.evaluate(async (element, count) => {
      for (let i = 0; i <= count; i++) {
        element.scrollTop = ((element.scrollHeight - element.clientHeight) * i) / count
        await new Promise(requestAnimationFrame)
      }
    }, steps)
  }
}
