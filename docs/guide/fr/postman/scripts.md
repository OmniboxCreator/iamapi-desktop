---
title: Scripts Postman, de pm.* à bru.*
description: Quels appels pm.* l’import traduit, ce que devient le script, et comment adapter les autres.
---
# Scripts Postman

L’import garde votre JavaScript et ne remplace que les appels propres à Postman. Ce script :

<<< @/examples/postman/tests.js

devient :

<<< @/examples/postman/translated.js

Un script qui demande un jeton avant la requête est traduit aussi :

<<< @/examples/postman/pre-request.js

De courtes fonctions comme `pmJson` sont écrites en tête du script quand aucun appel ne fait la même chose à lui seul. Le script s’exécute une fois [les scripts de la collection autorisés](/fr/scripts/running).

## Quand un appel n’a pas d’équivalent

Le script entier est gardé en commentaire. Sa première ligne nomme les appels à adapter, et le rapport aussi. Rien n’est deviné : un script qui ferait autre chose que dans Postman ne s’exécute pas.

1. Ouvrez le volet **Scripts** de la requête.
2. Remplacez les appels nommés, à l’aide de [la référence](/fr/scripts/reference).
3. Retirez les marques `//` et envoyez vers un serveur de test.

Un script reste aussi en commentaire quand son JavaScript ne se lit pas, ou quand une valeur secrète ne pouvait pas en être retirée sans risque.

## Appels traduits

<!-- names: postman -->

| Dans Postman | Devient |
|---|---|
| `pm.environment.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn`, `.name` | `bru.getEnvVar` et semblables, `bru.interpolate`, `bru.getEnvName` |
| `pm.collectionVariables.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn` | `bru.getCollectionVar` et semblables |
| `pm.globals.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn` | `bru.getGlobalEnvVar` et semblables |
| `pm.variables.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn` | La valeur la plus proche ; `.set` écrit `bru.setVar` |
| `pm.iterationData.get(name)`, `.has`, `.unset`, `.toObject`, `.toJSON` | `bru.runner.iterationData`, vide quand vous envoyez une seule requête |
| `pm.request.url`, `pm.request.method`, `pm.request.body.raw` | `req`. On peut aussi leur donner une valeur avant la requête |
| `pm.request.url.toString()`, `.getHost`, `.getPath`, `.getQueryString` | `req.getUrl`, `req.getHost` et semblables |
| `pm.request.url.query`, `pm.request.url.query.add(item)`, `.append`, `.prepend`, `.insert`, `.insertAfter`, `.upsert`, `.remove`, `.clear`, `.populate`, `.repopulate`, `.assimilate`, `.get`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.indexOf`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject`, `.toJSON`, `.toString` | Une petite fonction ajoutée au script, qui lit et récrit l’adresse |
| `pm.request.addQueryParams(list)`, `.removeQueryParams`, `pm.request.url.addQueryParams(list)`, `.removeQueryParams` | La même fonction |
| `pm.request.headers.get(name)`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.indexOf`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject`, `.add`, `.upsert`, `.remove` | `req.getHeader`, `req.headerList`. `.remove` avant la requête seulement |
| `pm.response.code`, `.status`, `.reason()`, `.responseTime`, `.responseSize`, `.size()`, `.text()`, `.json()` | `res` |
| `pm.response.headers.get(name)`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.indexOf`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject` | Les en-têtes tels que le serveur les a écrits |
| `pm.cookies.get(name)`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject`, `.jar()` | `bru.cookies`. Le bocal garde les fonctions de Postman |
| `pm.sendRequest(request, callback)` | `bru.sendRequest`. Comme dans Postman, 4xx et 5xx ne sont pas des erreurs. Les champs de fichier ne sont pas pris en charge |
| `pm.test(name, fn)`, `pm.expect(value)` | `test`, `expect`. Un test avec `done` l’attend |
| `pm.info.requestName`, `.requestId`, `.eventName`, `.iteration`, `.iterationCount` | `req.getName`, ou la valeur elle-même |
| `pm.execution.skipRequest()`, `.setNextRequest(name)` | `bru.runner`. `.setNextRequest` attend un nom, pas un identifiant |
| `pm.execution.runRequest(id)` | `bru.runRequest`, mais il faut remplacer l’identifiant : voir plus bas |
| `pm.vault.get(name)`, `.set`, `.unset` | `bru.getSecretVar('vault_…')` et semblables |
| `pm.visualizer.set(template, data)`, `.clear()` | `bru.visualize`. **Ouvrir la page** la montre |
| `pm.require(name)` | `require`, pour les bibliothèques ci-dessous |

Une option inconnue de `pm.sendRequest`, ou une façon inhabituelle d’écrire un appel, est signalée elle aussi au lieu d’être traduite.

## Vérifications de la réponse

Elles marchent aussi avec `.not`, et écrites `pm.expect(pm.response).to…`.

<!-- names: postman-checks -->

| Dans Postman | Sens |
|---|---|
| `pm.response.to.have.status(200)`, `.header(name, value)`, `.body(text)`, `.jsonBody(path, value)`, `.jsonSchema(schema)` | Un nombre est le code, un texte la raison |
| `pm.response.to.be.ok`, `.accepted`, `.withoutContent` | 200, 202, 204 |
| `pm.response.to.be.badRequest`, `.unauthorized`, `.unauthorised`, `.forbidden`, `.notFound`, `.notAcceptable`, `.rateLimited` | 400, 401, 403, 404, 406, 429 |
| `pm.response.to.be.info`, `.success`, `.redirection`, `.clientError`, `.serverError`, `.error` | 1xx, 2xx, 3xx, 4xx, 5xx, et 4xx ou 5xx |
| `pm.response.to.be.json`, `.withBody` | Corps en JSON, corps non vide |
| `pm.response.to.have.responseTime` | Suivi d’une comparaison : `.below(500)` |

## Anciens scripts

<!-- names: postman-former -->

| Dans Postman | Sens |
|---|---|
| `postman.setEnvironmentVariable(name, value)`, `.getEnvironmentVariable`, `.clearEnvironmentVariable`, `.clearEnvironmentVariables` | Variables de l’environnement |
| `postman.setGlobalVariable(name, value)`, `.getGlobalVariable`, `.clearGlobalVariable`, `.clearGlobalVariables` | Variables globales |
| `postman.getResponseHeader(name)`, `.getResponseCookie(name)` | En-tête ou cookie reçu |
| `postman.setNextRequest(name)` | La requête suivante d’une exécution, par son nom |

<!-- names: postman-older -->

| Variable | Sens |
|---|---|
| `tests['name'] = true` | Un test |
| `responseBody`, `responseCode.code`, `responseTime`, `responseHeaders['X-Id']`, `responseCookies` | La réponse |
| `environment['name']`, `globals['name']`, `data['name']` | Variables |
| `request.url`, `iteration` | La requête, l’itération |

`xml2Json` n’a pas d’équivalent. Employez `require('xml2js')`.

## Bibliothèques

`require` et `pm.require` marchent pour ces noms. Un autre est signalé.

<!-- names: postman-libraries -->

| Nom |
|---|
| `ajv`, `atob`, `btoa`, `buffer`, `chai`, `cheerio`, `crypto-js`, `lodash`, `moment`, `tv4`, `url`, `uuid`, `xml2js` |

`CryptoJS`, `_`, `cheerio` et `tv4`, que Postman donne sans `require`, sont chargées par le script.

## `pm.execution.runRequest`

Le fichier exporté ne dit pas quelle requête désigne l’identifiant. Dans le script, remplacez-le par le chemin de la requête dans la collection, comme `'Customers/Read a customer'`, puis retirez les marques `//`.

## Ce qui diffère de Postman

- Les variables écrites par un script restent en mémoire jusqu’à la fermeture d’IamApi.
- Le premier envoi vers chaque serveur demande votre accord.
- Un `pm.sendRequest` seul sur sa ligne attend sa réponse avant que la requête parte.
