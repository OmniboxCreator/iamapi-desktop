// Ce que Bruno 4.4.0 fait des collections de ce dossier, pour les essais de `core::convert::postman`.
//
//   npm install --ignore-scripts @usebruno/cli@4.4.0        (dans un dossier vide)
//   IAMAPI_ECRIRE=<sortie> cargo test -p iamapi-core postman::tests::bruno::write -- --ignored
//   node releve.mjs <ce dossier vide> <fixtures/postman> <sortie>
//
// bruno.json : chaque fichier que donnerait l'import de Bruno (`@usebruno/converters`, puis `@usebruno/filestore`).
// octets.json : ce que `bru run` envoie pour chaque requête de nos propres conversions, écrites dans <sortie>.
import { spawnSync, spawn } from 'node:child_process'
import { createServer } from 'node:net'
import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join, relative } from 'node:path'

const [outils, fixtures, sortie] = process.argv.slice(2)
const require = createRequire(join(outils, 'x.js'))
const { postmanToBruno, postmanToBrunoEnvironment } = require('@usebruno/converters')
const { stringifyRequest, stringifyFolder, stringifyCollection, stringifyEnvironment } = require('@usebruno/filestore')
const YAML = require('yaml')
const yml = { format: 'yml' }
const COLLECTIONS = ['boutique', 'ancienne', 'authentifications']
const lire = (nom) => JSON.parse(readFileSync(join(fixtures, nom), 'utf8'))
const ecrire = (nom, valeur) => writeFileSync(join(fixtures, nom), JSON.stringify(valeur, null, 1) + '\n')

async function convertir() {
  const releve = {}
  for (const nom of COLLECTIONS) {
    const resultat = await postmanToBruno(lire(`${nom}.json`), { useWorkers: false })
    const collection = resultat.collection ?? resultat
    const fichiers = { '': YAML.parse(stringifyCollection(collection.root, { opencollection: '1.0.0', name: collection.name }, yml)) }
    const visiter = (elements, au) => {
      for (const un of elements) {
        let place = [au, un.name].filter(Boolean).join(' / ')
        while (fichiers[place]) place += '+'
        fichiers[place] = YAML.parse(un.type === 'folder' ? stringifyFolder(un.root, yml) : stringifyRequest(un, yml))
        visiter(un.items ?? [], place)
      }
    }
    visiter(collection.items, '')
    releve[nom] = fichiers
  }
  const environnement = postmanToBrunoEnvironment(lire('recette.postman_environment.json'))
  releve.environnement = YAML.parse(stringifyEnvironment(environnement, yml))
  ecrire('bruno.json', releve)
}

const fichiersDe = (dossier) => readdirSync(dossier, { withFileTypes: true }).flatMap((un) => {
  const place = join(dossier, un.name)
  if (un.isDirectory()) return un.name === 'environments' ? [] : fichiersDe(place)
  return un.name.endsWith('.yml') && !['folder.yml', 'opencollection.yml'].includes(un.name) ? [place] : []
})

/** Un seul échange par connexion ; rend les octets, un caractère chacun. */
function temoin(recus) {
  return createServer((prise) => {
    let texte = ''
    prise.on('data', (morceau) => {
      texte += morceau.toString('latin1')
      const fin = texte.indexOf('\r\n\r\n')
      const longueur = Number(/^content-length: *(\d+)/im.exec(texte)?.[1] ?? 0)
      if (fin < 0 || texte.length < fin + 4 + longueur) return
      recus.push(texte)
      texte = ''
      const jeton = JSON.stringify({ access_token: 'acces-1', token_type: 'Bearer', expires_in: 3600 })
      const corps = recus.at(-1).includes(' /jeton HTTP') ? jeton : 'ok'
      const type = corps === jeton ? 'application/json' : 'text/plain'
      prise.end(`HTTP/1.1 200 OK\r\nContent-Type: ${type}\r\nContent-Length: ${corps.length}\r\nConnection: close\r\n\r\n${corps}`)
    })
    prise.on('error', () => {})
  })
}

async function envoyer() {
  const recus = []
  const serveur = temoin(recus)
  await new Promise((pret) => serveur.listen(0, '127.0.0.1', pret))
  const hote = `127.0.0.1:${serveur.address().port}`
  const releve = {}
  for (const nom of COLLECTIONS) {
    const racine = join(sortie, nom)
    spawnSync('sh', ['-c', `grep -rl HOTE . | xargs -d '\\n' sed -i 's/HOTE/${hote}/g'`], { cwd: racine })
    for (const fichier of fichiersDe(racine).sort()) {
      const place = relative(racine, fichier)
      // Chaque variable citée sans valeur vaut `v-<nom>`, comme dans l'essai.
      const texte = fichiersDe(racine).concat(join(racine, 'opencollection.yml')).map((un) => readFileSync(un, 'utf8')).join('\n')
      const noms = new Set([...texte.matchAll(/\{\{([a-z_0-9]+)\}\}/g)].map((un) => un[1]))
      const declares = YAML.parse(readFileSync(join(racine, 'opencollection.yml'), 'utf8')).request?.variables ?? []
      for (const { name } of declares) noms.delete(name)
      const variables = [...noms].flatMap((un) => ['--env-var', `${un}=v-${un}`])
      recus.length = 0
      await new Promise((fini) => {
        const bru = spawn(join(outils, 'node_modules/.bin/bru'), ['run', place, ...variables], { cwd: racine, stdio: 'ignore' })
        bru.on('close', fini)
      })
      releve[`${nom}/${place}`] = recus.map((un) => un.replaceAll(hote, 'HOTE'))
    }
  }
  serveur.close()
  ecrire('octets.json', releve)
}

await convertir()
if (sortie) await envoyer()
