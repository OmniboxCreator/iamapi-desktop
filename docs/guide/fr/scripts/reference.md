---
description: Toutes les fonctions de bru, req et res dans les scripts d’IamApi, avec sendRequest, les tests et la recherche dans le corps.
---
# Référence des scripts

Trois objets sont toujours là : `bru` pour la collection et les autres requêtes, `req` pour la requête, et `res` pour la réponse, après elle seulement. Un script peut employer `await` directement.

Vous débutez ? Commencez par [Exécuter des scripts](/fr/scripts/running) et les [recettes](/fr/scripts/recipes).

## `bru`

### Variables

<!-- names: bru -->

| Fonction | Ce qu’elle fait |
|---|---|
| `bru.getVar(name)`, `.setVar(name, value)`, `.hasVar(name)`, `.deleteVar(name)` | Lire, écrire, tester ou retirer une valeur de cette session. Elle passe avant tous les fichiers |
| `bru.getAllVars()`, `.deleteAllVars()` | Toutes, dans un objet ; les retirer toutes |
| `bru.getEnvVar(name)`, `.setEnvVar(name, value)`, `.hasEnvVar(name)`, `.deleteEnvVar(name)`, `.getAllEnvVars()`, `.deleteAllEnvVars()` | De même pour l’environnement actif |
| `bru.getCollectionVar(name)`, `.setCollectionVar(name, value)`, `.hasCollectionVar(name)`, `.deleteCollectionVar(name)`, `.getAllCollectionVars()`, `.deleteAllCollectionVars()` | De même pour la collection |
| `bru.getGlobalEnvVar(name)`, `.setGlobalEnvVar(name, value)`, `.hasGlobalEnvVar(name)`, `.deleteGlobalEnvVar(name)`, `.getAllGlobalEnvVars()`, `.deleteAllGlobalEnvVars()` | De même pour les variables globales |
| `bru.getFolderVar(name)`, `.getRequestVar(name)` | Lire une variable du dossier ou de la requête |
| `bru.getProcessEnv(name)` | Lire une clé du [fichier `.env`](/fr/variables/dotenv), après votre accord |
| `bru.interpolate(text)` | Remplacer les `{{variables}}` d’un texte ou d’un objet |

### Secrets

<!-- names: bru -->

| Fonction | Ce qu’elle fait |
|---|---|
| `bru.getSecretVar(name)` | Lire une variable secrète |
| `await bru.setSecretVar(name, value)` | Ranger une nouvelle valeur au coffre, après votre accord. La variable doit déjà être déclarée secrète |
| `await bru.deleteSecretVar(name)` | Retirer la valeur du coffre, après votre accord |

### Envoyer d’autres requêtes

<!-- names: bru -->

| Fonction | Ce qu’elle fait |
|---|---|
| `await bru.sendRequest(options)` | Envoyer une requête et rendre sa réponse. Voir plus bas |
| `await bru.runRequest('folder/name')` | Jouer une autre requête de la collection, avec ses scripts et son authentification. Le chemin n’a pas de `.yml` |
| `await bru.sleep(ms)` | Attendre |

### Montrer

<!-- names: bru -->

| Fonction | Ce qu’elle fait |
|---|---|
| `bru.visualize(type, options)` | Ajouter un tableau aux résultats, ou préparer une page. [Exemple](/fr/scripts/recipes#montrer-un-tableau-ou-une-page) |
| `bru.clearVisualizations()` | Les retirer |
| `await bru.getTestResults()`, `.getAssertionResults()` | Les tests de ce script, ou les vérifications sans code, avec un résumé |

### Exécution

<!-- names: bru -->

| Fonction | Ce qu’elle fait |
|---|---|
| `bru.runner.skipRequest()` | Avant la requête : ne pas l’envoyer |
| `bru.runner.setNextRequest(name)`, `.stopExecution()` | À l’exécution d’un dossier ou d’une collection : jouer ensuite cette requête, désignée par son chemin sans `.yml` ou par son nom ; `null` finit l’itération. `stopExecution` arrête tout. Sans effet quand vous envoyez une seule requête |
| `bru.setNextRequest(name)` | Comme `bru.runner.setNextRequest` |
| `bru.runner.iterationIndex`, `.totalIterations` | Rang de l’itération, à partir de 0, et nombre d’itérations. `undefined` quand vous envoyez une seule requête |
| `bru.runner.iterationData.get(name)`, `.has(name)`, `.set(name, value)`, `.unset(name)`, `.stringify()` | La ligne du fichier de données. Un changement vaut jusqu’à l’itération suivante. Quand vous envoyez une seule requête, valeurs communes à ses scripts, vides au départ |
| `bru.getEnvName()`, `.getCollectionName()` | Nom de l’environnement, de la collection |
| `bru.cwd()`, `.isSafeMode()` | Toujours `'.'` et `true` |

Un nom peut avoir des lettres sans accent, des chiffres, `-`, `_` et `.`. Une valeur écrite par un script part telle quelle : les `{{variables}}` qu’elle contient ne sont pas remplacées.

### Cookies

Sans `jar()`, ces fonctions concernent les cookies de l’adresse de la requête. Celles qui changent quelque chose rendent une promesse, ou prennent une fonction de rappel en dernier argument.

<!-- names: bru -->

| Fonction | Ce qu’elle fait |
|---|---|
| `bru.cookies.get(name)`, `.has(name)`, `.one(name)` | Valeur d’un cookie, s’il existe, ou le cookie entier |
| `bru.cookies.all()`, `.count()`, `.idx(i)`, `.indexOf(name)`, `.toObject()`, `.toJSON()`, `.toString()` | La liste, et ses autres formes |
| `bru.cookies.each(fn)`, `.map(fn)`, `.filter(fn)`, `.find(fn)`, `.reduce(fn, start)` | Parcourir la liste |
| `await bru.cookies.add(cookie)`, `.append(cookie)`, `.upsert(cookie)` | Ajouter ou remplacer un cookie : `{ key, value, path, expires }` |
| `await bru.cookies.remove(name)`, `.delete(name)`, `.clear()` | En retirer un, ou tous ceux de l’adresse |
| `bru.cookies.jar()` | Les cookies de n’importe quelle adresse |
| `await bru.cookies.jar().getCookie(url, name)`, `.getCookies(url)`, `.hasCookie(url, name)` | Lire ceux d’une adresse |
| `await bru.cookies.jar().setCookie(url, name, value)`, `.setCookies(url, list)` | Les écrire. `setCookie` prend aussi un objet cookie |
| `await bru.cookies.jar().deleteCookie(url, name)`, `.deleteCookies(url)`, `.clear()` | En retirer un, ceux d’une adresse, ou tous |

### Options de `sendRequest`

<<< @/examples/scripts/before-form.js

Options admises : `url`, `method`, `headers`, `data`, `params`, `timeout` en millisecondes et `responseType` (`json`, `text` ou `arraybuffer`). Toute autre option est une erreur, jamais ignorée en silence. Une simple adresse suffit aussi : `bru.sendRequest(url)`.

La réponse a `status`, `statusText`, `headers`, `data` et `responseTime`. Un statut hors de 200 à 299 lève une erreur, dont `response` porte la réponse. Le proxy et les certificats de la collection servent ; son authentification et ses en-têtes communs, non.

Les `{{variables}}` ne sont pas remplacées dans ces options. Employez `bru.interpolate` :

<<< @/examples/scripts/before-interpolate.js

## `req`

<!-- names: req -->

| Fonction | Ce qu’elle fait |
|---|---|
| `req.getUrl()`, `.setUrl(url)` | Adresse, avec ses `{{variables}}` avant la requête |
| `req.getHost()`, `.getPath()`, `.getQueryString()`, `.getPathParams()` | Parties de l’adresse |
| `req.getMethod()`, `.setMethod(method)` | Méthode |
| `req.getHeader(name)`, `.getHeaders()` | Un en-tête, ou une copie de tous |
| `req.setHeader(name, value)`, `.setHeaders(object)` | En écrire un, ou les remplacer tous |
| `req.deleteHeader(name)`, `.deleteHeaders(names)` | En retirer un ou plusieurs, automatiques compris |
| `req.getBody()`, `.setBody(value)` | Corps. Un corps JSON se lit et s’écrit comme un objet. `{ raw: true }` garde le texte |
| `req.getTimeout()`, `.setTimeout(ms)`, `.setMaxRedirects(count)` | Délai et redirections de cet envoi |
| `req.getName()`, `.getTags()`, `.getAuthMode()` | Nom, étiquettes et type d’authentification |
| `req.getExecutionMode()` | `standalone` dans l’application, `cli` dans la [commande](/fr/help/command-line) |
| `req.disableParsingResponseJson()` | Donne le corps de la réponse en texte aux scripts suivants |
| `req.url`, `.method`, `.headers`, `.body`, `.timeout` | Les mêmes, en propriétés. Elles se modifient : `req.headers['X-Id'] = '1'` |
| `req.name`, `.tags`, `.pathParams` | Les mêmes, en lecture seule |
| `req.headerList.get(name)`, `.has(name)`, `.one(name)` | Valeur d’un en-tête, s’il existe, ou `{ key, value }` |
| `req.headerList.all()`, `.count()`, `.idx(i)`, `.indexOf(name)`, `.toObject()`, `.toJSON()`, `.toString()` | La liste, et ses autres formes |
| `req.headerList.each(fn)`, `.map(fn)`, `.filter(fn)`, `.find(fn)`, `.reduce(fn, start)` | Parcourir la liste |
| `req.headerList.add(header)`, `.upsert(header)`, `.remove(name)`, `.clear()`, `.populate(list)`, `.repopulate(list)`, `.assimilate(list, prune)` | Changer la liste, avant la requête |

Après la réponse, `req` montre la requête telle qu’elle est partie, et la modifier n’a pas d’effet.

## `res`

<!-- names: res -->

| Fonction | Ce qu’elle fait |
|---|---|
| `res.getStatus()`, `.getStatusText()` | `200`, `OK` |
| `res.getBody()` | Corps, en objet si c’est du JSON. `{ raw: true }` donne le texte |
| `res.getHeader(name)`, `.getHeaders()` | Un en-tête, ou tous. `set-cookie` est une liste |
| `res.getResponseTime()`, `.getSize()`, `.getUrl()` | Millisecondes, `{ header, body, total }` en octets, dernière adresse après redirections |
| `res.getDataBuffer()` | Les octets reçus, dans un `Buffer` |
| `res.setBody(value)` | Remplacer le corps pour les scripts suivants. La réponse à l’écran ne change pas |
| `res.status`, `.statusText`, `.headers`, `.body`, `.responseTime`, `.url` | Les mêmes, en propriétés |
| `res(path, …filters)` | Chercher dans le corps. Voir plus bas |
| `res.headerList.get(name)`, `.has(name)`, `.one(name)` | Valeur d’un en-tête, s’il existe, ou `{ key, value }` |
| `res.headerList.all()`, `.count()`, `.idx(i)`, `.indexOf(name)`, `.toObject()`, `.toJSON()`, `.toString()` | La liste, et ses autres formes |
| `res.headerList.each(fn)`, `.map(fn)`, `.filter(fn)`, `.find(fn)`, `.reduce(fn, start)` | Parcourir la liste |
| `res.headerList.add(header)`, `.upsert(header)`, `.remove(name)`, `.clear()`, `.populate(list)`, `.repopulate(list)`, `.assimilate(list, prune)` | Existent, mais refusent : une liste reçue ne change pas |

### Chercher dans le corps

<<< @/examples/scripts/tests-query.js

`[*]` prend tous les éléments, `..nom` cherche à toute profondeur, `[?(@.price > 10)]` filtre sur un champ, et `[?]` prend une fonction ou un objet donné ensuite.

## Tests

`test(nom, fonction)` ajoute un résultat. `expect` et `assert` viennent de [Chai](https://www.chaijs.com/api/bdd/), avec trois vérifications de plus :

- `expect(res.body).to.be.json`
- `expect(res.body).to.have.jsonBody('address.city', 'Lyon')`
- `expect(res.body).to.have.jsonSchema(schema)`

## Aussi disponibles

`console.log`, `.info`, `.debug`, `.warn` et `.error`, `setTimeout`, `setInterval` et leurs `clear…`, `require` et [les bibliothèques](/fr/scripts/libraries), `atob`, `btoa`, `Buffer`, `URL`, `URLSearchParams`.

## Dans Bruno, pas encore ici

Employer l’un d’eux arrête le script avec une erreur qui le nomme.

<!-- names: absent -->

| Nom | Ce que c’est |
|---|---|
| `bru.getOauth2CredentialVar`, `bru.resetOauth2Credential` | Lire dans un script un jeton du [formulaire OAuth 2.0](/fr/auth/oauth2) |
| `bru.grpc`, `bru.utils` | Appels gRPC, et outils divers |
| `req.onFail` | Fonction appelée quand une requête échoue |
| `crypto`, `path` | Modules de Node.js. Pour les empreintes et les signatures, employez `crypto-js` |
