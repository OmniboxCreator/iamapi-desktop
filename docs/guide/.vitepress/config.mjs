import { existsSync, readFileSync } from 'node:fs'
import { defineConfig } from 'vitepress'

const guide = new URL('../', import.meta.url)
const version = readFileSync(new URL('version', guide), 'utf8').trim()
const site = 'https://omniboxcreator.github.io/iamapi-desktop/'
const repository = 'https://github.com/OmniboxCreator/iamapi-desktop'

// Ordre de lecture. scripts/docs.py vérifie que chaque page y est. Les titres viennent des pages.
const menu = [
  ['Get started', 'Démarrer', ['start/install', 'start/first-request', 'start/from-postman', 'start/from-bruno']],
  ['Requests', 'Requêtes', ['requests/build', 'requests/bodies', 'requests/responses', 'requests/curl', 'requests/shortcuts']],
  ['Collections', 'Collections', ['collections/files', 'collections/run', 'collections/git']],
  ['Variables and secrets', 'Variables et secrets', ['variables/variables', 'variables/environments', 'variables/dotenv', 'vault/vault', 'vault/servers']],
  ['Authentication', 'Authentification', ['auth/overview', 'auth/simple', 'auth/oauth2', 'auth/digest-ntlm-kerberos', 'auth/signatures']],
  ['Network', 'Réseau', ['network/cookies', 'network/proxy', 'network/certificates']],
  ['Tests and scripts', 'Tests et scripts', ['scripts/assertions', 'scripts/running', 'scripts/recipes', 'scripts/reference', 'scripts/libraries']],
  ['Postman import', 'Import Postman', ['postman/import', 'postman/scripts']],
  ['Help', 'Aide', ['help/data', 'help/update', 'help/troubleshooting', 'help/faq', 'help/limits', 'help/command-line', 'help/continuous-integration', 'help/contribute']],
]

function sidebar(prefix, column) {
  const page = (slug) => {
    const file = new URL(`.${prefix}${slug}.md`, guide)
    const title = existsSync(file) && readFileSync(file, 'utf8').match(/^# (.+)$/m)?.[1].replaceAll('`', '')
    return title ? [{ text: title, link: prefix + slug }] : []
  }
  return menu.map((row) => ({ text: row[column], items: row[2].flatMap(page) }))
}

const nav = (download, home, page) => [
  { text: `v${version}`, link: `${repository}/blob/main/CHANGELOG.md` },
  { text: download, link: `${repository}/releases` },
  { text: home, link: site + page, target: '_self' },
]
const editLink = (text) => ({ pattern: `${repository}/edit/main/docs/guide/:path`, text })

const french = {
  nav: nav('Télécharger', 'Site', 'index.html'),
  sidebar: sidebar('/fr/', 1),
  editLink: editLink('Corriger cette page sur GitHub'),
  outline: { label: 'Sur cette page', level: [2, 3] },
  docFooter: { prev: 'Page précédente', next: 'Page suivante' },
  darkModeSwitchLabel: 'Apparence',
  lightModeSwitchTitle: 'Passer au thème clair',
  darkModeSwitchTitle: 'Passer au thème sombre',
  sidebarMenuLabel: 'Menu',
  returnToTopLabel: 'Haut de la page',
  langMenuLabel: 'Changer de langue',
  skipToContentLabel: 'Aller au contenu',
  footer: { message: 'Licence MIT', copyright: '' },
}
const frenchSearch = {
  button: { buttonText: 'Rechercher', buttonAriaLabel: 'Rechercher' },
  modal: {
    displayDetails: 'Afficher le détail',
    resetButtonTitle: 'Effacer la recherche',
    backButtonTitle: 'Fermer la recherche',
    noResultsText: 'Aucun résultat pour',
    footer: {
      selectText: 'ouvrir', selectKeyAriaLabel: 'Entrée',
      navigateText: 'choisir', navigateUpKeyAriaLabel: 'Flèche vers le haut', navigateDownKeyAriaLabel: 'Flèche vers le bas',
      closeText: 'fermer', closeKeyAriaLabel: 'Échap',
    },
  },
}

export default defineConfig({
  base: '/iamapi-desktop/docs/',
  title: 'IamApi',
  srcExclude: ['examples/**'],
  sitemap: { hostname: `${site}docs/` },
  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/iamapi-desktop/docs/icon.svg' }],
    ['meta', { name: 'theme-color', content: '#091519' }],
  ],
  locales: {
    root: { label: 'English', lang: 'en', titleTemplate: ':title · IamApi documentation' },
    fr: { label: 'Français', lang: 'fr', titleTemplate: ':title · Documentation IamApi', themeConfig: french },
  },
  themeConfig: {
    logo: '/icon.svg',
    nav: nav('Download', 'Website', 'en.html'),
    sidebar: sidebar('/', 0),
    editLink: editLink('Edit this page on GitHub'),
    outline: { level: [2, 3] },
    footer: { message: 'MIT License', copyright: '' },
    search: {
      provider: 'local',
      options: {
        locales: { fr: { translations: frenchSearch } },
        // « reseau » trouve « réseau ».
        miniSearch: { options: { processTerm: (term) => term.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '') } },
      },
    },
  },
  markdown: {
    // Le thème clair habituel descend sous 4,5:1 pour certains mots.
    theme: { light: 'github-light-high-contrast', dark: 'github-dark' },
    config(md) {
      // `{{nom}}` est écrit pour IamApi, pas pour Vue. Les blocs de code ont déjà cette marque.
      const inline = md.renderer.rules.code_inline
      md.renderer.rules.code_inline = (...args) => inline(...args).replace('<code', '<code v-pre')
    },
  },
  // Ce que lisent les moteurs de recherche et les aperçus de liens. `scripts/docs.py --pages` le contrôle.
  transformHead({ pageData, title, description }) {
    const path = pageData.relativePath.replace(/^fr\//, '').replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '.html')
    if (pageData.isNotFound) return []
    const french = pageData.relativePath.startsWith('fr/')
    const own = french ? 'fr/' : ''
    const address = (prefix) => `${site}docs/${prefix}${path}`
    const link = (rel, prefix, hreflang) => ['link', { rel, href: address(prefix), ...(hreflang && { hreflang }) }]
    const card = {
      'og:type': 'article', 'og:site_name': 'IamApi', 'og:locale': french ? 'fr_FR' : 'en_US',
      'og:url': address(own), 'og:title': title, 'og:description': description,
      'og:image': `${site}images/social-${french ? 'fr' : 'en'}.png`, 'og:image:width': '1200', 'og:image:height': '630',
      'og:image:alt': french ? 'IamApi, une requête et sa réponse' : 'IamApi, a request and its response',
    }
    const trail = [['IamApi', site + (french ? '' : 'en.html')], ['Documentation', `${site}docs/${own}`]]
    if (path) trail.push([pageData.title, address(own)])
    const itemListElement = trail.map(([name, item], index) => ({ '@type': 'ListItem', position: index + 1, name, item }))
    return [
      link('canonical', own), link('alternate', '', 'en'), link('alternate', 'fr/', 'fr'), link('alternate', '', 'x-default'),
      ...Object.entries(card).map(([property, content]) => ['meta', { property, content }]),
      ['meta', { name: 'twitter:card', content: 'summary_large_image' }],
      ['script', { type: 'application/ld+json' }, JSON.stringify({ '@context': 'https://schema.org', '@type': 'BreadcrumbList', itemListElement })],
    ]
  },
})
