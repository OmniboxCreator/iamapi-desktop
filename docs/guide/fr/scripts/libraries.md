---
description: Les bibliothèques JavaScript fournies avec les scripts d’IamApi, ce qui manque à chacune, et comment charger ses propres fichiers.
---
# Bibliothèques

Chargez une bibliothèque avec `require('nom')`. Elles sont dans IamApi : rien n’est téléchargé.

<!-- names: libraries -->

| Nom | Usage | Ce qui manque |
|---|---|---|
| `ajv`, `ajv-formats` | Contrôler des données avec un schéma JSON. Aussi présentes sous `Ajv` et `addFormats` | |
| `atob`, `btoa` | Base64. Aussi présentes sans `require` | |
| `axios` | Envoyer une requête, avec les mêmes accords que `bru.sendRequest`. A `get`, `post`, `create` et semblables | Les intercepteurs, `defaults`, `postForm` et semblables |
| `buffer` | Octets. `Buffer` est aussi présent sans `require` | |
| `chai` | `expect` et `assert`, déjà présents sans `require` | |
| `cheerio` | Lire du HTML avec des sélecteurs | |
| `crypto-js` | Empreintes, HMAC, AES | |
| `jsonwebtoken` | Signer, contrôler et lire un JWT, avec des clés HMAC, RSA ou EC. Aussi présente sous `jwt` | |
| `lodash` | Travailler sur des listes et des objets | |
| `moment` | Dates. Aussi présente sans `require` | Les langues autres que l’anglais |
| `nanoid` | Identifiants courts au hasard. Aussi présente sans `require` | `customAlphabet` et les autres fonctions |
| `node-fetch` | Envoyer une requête, avec les mêmes accords | `Request`, `blob`, les flux |
| `tv4` | Contrôler des données avec un ancien schéma JSON (draft 4) | |
| `url` | `URL` et `URLSearchParams`, aussi présents sans `require` | |
| `uuid` | `v4` et `validate` | Les autres versions |
| `xml2js` | Changer du XML en objets | |

Employer une fonction qui manque arrête le script avec une erreur qui la nomme.

## Signer un JWT

<<< @/examples/scripts/before-jwt.js

Avec `RS256` ou `ES256`, donnez la clé privée au format PEM, depuis une variable secrète.

## Vos fichiers et vos paquets

`require('./lib/money.js')` charge un fichier de la collection, depuis sa racine. Les fichiers `.js`, `.cjs` et `.json` sont admis, jamais un fichier caché ni un fichier hors de la collection. Un nom absent de la liste ci-dessus est cherché dans le dossier `node_modules` de la collection ; un paquet qui a besoin de Node.js lui-même, de `fs` par exemple, ne fonctionne pas.

Les deux demandent l’accord **Autoriser aussi la lecture des fichiers JS, CJS et JSON de cette collection, y compris node_modules**. `import` n’est pas pris en charge.

## Dates et langues

`toLocaleString('fr-FR')` et les fuseaux horaires n’ont pas d’effet : le résultat suit le format américain, et le journal le dit. Employez `moment` avec un format explicite.
