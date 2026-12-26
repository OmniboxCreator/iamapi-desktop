// Le faux cœur ne doit pas être livré. `--fake` : le même contrôle doit le trouver dans la démonstration, sinon il
// réussirait à vide. `--exe <fichier>` : dans un exécutable, où Tauri compresse les fichiers mais garde leurs noms.
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const fake = process.argv.includes('--fake')
const exe = process.argv[process.argv.indexOf('--exe') + 1]
const problems = []
let what

if (process.argv.includes('--exe')) {
  const names = [...new Set(readFileSync(exe, 'latin1').match(/assets\/(?:fake|index)-[\w-]+\.js/g))]
  what = `${exe} : ${names.join(', ')}`
  if (!names.some((name) => name.includes('/index-'))) problems.push("aucun nom de fichier de l'interface : ce contrôle ne voit rien")
  if (names.some((name) => name.includes('/fake-')) !== fake) problems.push(fake ? 'faux cœur introuvable' : 'faux cœur présent')
} else {
  const dir = fake ? 'dist-fake' : 'dist'
  const files = readdirSync(dir, { recursive: true, withFileTypes: true }).filter((f) => f.isFile())
  const texts = files.map((f) => ({ name: f.name, text: readFileSync(join(f.parentPath, f.name), 'latin1') }))
  what = `${dir}/ : ${files.length} fichiers`
  if (texts.some((f) => f.text.includes('iamapi-fake-core')) !== fake)
    problems.push(fake ? 'faux cœur introuvable dans dist-fake/' : 'faux cœur présent dans dist/')
  for (const { name, text } of texts)
    // Espaces de noms XML, textes d'aide et ce poste (retour OAuth 2.0) mis à part, aucune adresse ne doit être citée.
    for (const [url] of text.matchAll(/https?:\/\/[a-z0-9][\w.-]*/gi))
      if (!fake && !/^http:\/\/www\.w3\.org$|^https:\/\/svelte\.dev$|^http:\/\/127\.0\.0\.1$/.test(url)) problems.push(`${name} cite ${url}`)
}

if (problems.length) {
  console.error([what, ...problems].join('\n'))
  process.exit(1)
}
console.log(`${what}, contrôle du faux cœur réussi`)
