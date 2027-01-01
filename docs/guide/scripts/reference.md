---
description: Every function of bru, req and res in IamApi scripts, with sendRequest, tests and body searches.
---
# Script reference

Three objects are always there: `bru` for the collection and other requests, `req` for the request, and `res` for the response, after it only. Scripts can use `await` directly.

New to scripts? Start with [Run scripts](/scripts/running) and the [recipes](/scripts/recipes).

## `bru`

### Variables

<!-- names: bru -->

| Function | What it does |
|---|---|
| `bru.getVar(name)`, `.setVar(name, value)`, `.hasVar(name)`, `.deleteVar(name)` | Read, set, test or remove a value for this session. It wins over every file |
| `bru.getAllVars()`, `.deleteAllVars()` | All of them, as an object; remove them all |
| `bru.getEnvVar(name)`, `.setEnvVar(name, value)`, `.hasEnvVar(name)`, `.deleteEnvVar(name)`, `.getAllEnvVars()`, `.deleteAllEnvVars()` | The same for the active environment |
| `bru.getCollectionVar(name)`, `.setCollectionVar(name, value)`, `.hasCollectionVar(name)`, `.deleteCollectionVar(name)`, `.getAllCollectionVars()`, `.deleteAllCollectionVars()` | The same for the collection |
| `bru.getGlobalEnvVar(name)`, `.setGlobalEnvVar(name, value)`, `.hasGlobalEnvVar(name)`, `.deleteGlobalEnvVar(name)`, `.getAllGlobalEnvVars()`, `.deleteAllGlobalEnvVars()` | The same for the global variables |
| `bru.getFolderVar(name)`, `.getRequestVar(name)` | Read a variable of the folder or of the request |
| `bru.getProcessEnv(name)` | Read a key of [the `.env` file](/variables/dotenv), after your agreement |
| `bru.interpolate(text)` | Replace the `{{variables}}` of a text or of an object |

### Secrets

<!-- names: bru -->

| Function | What it does |
|---|---|
| `bru.getSecretVar(name)` | Read a secret variable |
| `await bru.setSecretVar(name, value)` | Store a new value in the vault, after your agreement. The variable must already be declared secret |
| `await bru.deleteSecretVar(name)` | Remove the value from the vault, after your agreement |

### Send other requests

<!-- names: bru -->

| Function | What it does |
|---|---|
| `await bru.sendRequest(options)` | Send a request and return its response. See below |
| `await bru.runRequest('folder/name')` | Play another request of the collection, with its scripts and authentication. The path has no `.yml` |
| `await bru.sleep(ms)` | Wait |

### Show

<!-- names: bru -->

| Function | What it does |
|---|---|
| `bru.visualize(type, options)` | Add a table to the results, or prepare a page. [Example](/scripts/recipes#show-a-table-or-a-page) |
| `bru.clearVisualizations()` | Remove them |
| `await bru.getTestResults()`, `.getAssertionResults()` | The tests of this script, or the checks without code, with a summary |

### Run

<!-- names: bru -->

| Function | What it does |
|---|---|
| `bru.runner.skipRequest()` | Before the request: do not send it |
| `bru.runner.setNextRequest(name)`, `.stopExecution()` | When you run a folder or a collection: play this request next, given by its path without `.yml` or by its name; `null` ends the iteration. `stopExecution` ends the whole run. No effect when you send one request |
| `bru.setNextRequest(name)` | The same as `bru.runner.setNextRequest` |
| `bru.runner.iterationIndex`, `.totalIterations` | Rank of the iteration, from 0, and number of iterations. `undefined` when you send one request |
| `bru.runner.iterationData.get(name)`, `.has(name)`, `.set(name, value)`, `.unset(name)`, `.stringify()` | The row of the data file. Changes last until the next iteration. When you send one request, values shared by its scripts, empty at the start |
| `bru.getEnvName()`, `.getCollectionName()` | Name of the environment, of the collection |
| `bru.cwd()`, `.isSafeMode()` | Always `'.'` and `true` |

A name can use letters without accents, digits, `-`, `_` and `.`. A value set by a script is sent as it is: `{{variables}}` inside it are not replaced.

### Cookies

Without `jar()`, these functions concern the cookies of the address of the request. Those that change something return a promise, or take a callback as their last argument.

<!-- names: bru -->

| Function | What it does |
|---|---|
| `bru.cookies.get(name)`, `.has(name)`, `.one(name)` | Value of a cookie, whether it exists, or the whole cookie |
| `bru.cookies.all()`, `.count()`, `.idx(i)`, `.indexOf(name)`, `.toObject()`, `.toJSON()`, `.toString()` | The list, and other forms of it |
| `bru.cookies.each(fn)`, `.map(fn)`, `.filter(fn)`, `.find(fn)`, `.reduce(fn, start)` | Go through the list |
| `await bru.cookies.add(cookie)`, `.append(cookie)`, `.upsert(cookie)` | Add or replace a cookie: `{ key, value, path, expires }` |
| `await bru.cookies.remove(name)`, `.delete(name)`, `.clear()` | Remove one, or all those of the address |
| `bru.cookies.jar()` | The cookies of any address |
| `await bru.cookies.jar().getCookie(url, name)`, `.getCookies(url)`, `.hasCookie(url, name)` | Read those of an address |
| `await bru.cookies.jar().setCookie(url, name, value)`, `.setCookies(url, list)` | Write them. `setCookie` also takes a cookie object |
| `await bru.cookies.jar().deleteCookie(url, name)`, `.deleteCookies(url)`, `.clear()` | Remove one, those of an address, or all of them |

### Options of `sendRequest`

<<< @/examples/scripts/before-form.js

Accepted options: `url`, `method`, `headers`, `data`, `params`, `timeout` in milliseconds and `responseType` (`json`, `text` or `arraybuffer`). Any other option is an error, not ignored in silence. A simple address also works: `bru.sendRequest(url)`.

The response has `status`, `statusText`, `headers`, `data` and `responseTime`. A status outside 200 to 299 throws an error, whose `response` holds the answer. The proxy and the certificates of the collection are used; its authentication and its shared headers are not.

`{{variables}}` are not replaced in these options. Use `bru.interpolate`:

<<< @/examples/scripts/before-interpolate.js

## `req`

<!-- names: req -->

| Function | What it does |
|---|---|
| `req.getUrl()`, `.setUrl(url)` | Address, with its `{{variables}}` before the request |
| `req.getHost()`, `.getPath()`, `.getQueryString()`, `.getPathParams()` | Parts of the address |
| `req.getMethod()`, `.setMethod(method)` | Method |
| `req.getHeader(name)`, `.getHeaders()` | One header, or a copy of all of them |
| `req.setHeader(name, value)`, `.setHeaders(object)` | Write one, or replace them all |
| `req.deleteHeader(name)`, `.deleteHeaders(names)` | Remove one or several, automatic ones included |
| `req.getBody()`, `.setBody(value)` | Body. A JSON body is given and taken as an object. `{ raw: true }` keeps the text |
| `req.getTimeout()`, `.setTimeout(ms)`, `.setMaxRedirects(count)` | Time limit and redirects of this send |
| `req.getName()`, `.getTags()`, `.getAuthMode()` | Name, tags and type of authentication |
| `req.getExecutionMode()` | `standalone` in the application, `cli` in the [command](/help/command-line) |
| `req.disableParsingResponseJson()` | Gives the body of the response as text to the scripts that follow |
| `req.url`, `.method`, `.headers`, `.body`, `.timeout` | The same as properties. They can be changed: `req.headers['X-Id'] = '1'` |
| `req.name`, `.tags`, `.pathParams` | The same, read only |
| `req.headerList.get(name)`, `.has(name)`, `.one(name)` | Value of a header, whether it exists, or `{ key, value }` |
| `req.headerList.all()`, `.count()`, `.idx(i)`, `.indexOf(name)`, `.toObject()`, `.toJSON()`, `.toString()` | The list, and other forms of it |
| `req.headerList.each(fn)`, `.map(fn)`, `.filter(fn)`, `.find(fn)`, `.reduce(fn, start)` | Go through the list |
| `req.headerList.add(header)`, `.upsert(header)`, `.remove(name)`, `.clear()`, `.populate(list)`, `.repopulate(list)`, `.assimilate(list, prune)` | Change the list, before the request |

After the response, `req` shows the request as it was sent, and changing it has no effect.

## `res`

<!-- names: res -->

| Function | What it does |
|---|---|
| `res.getStatus()`, `.getStatusText()` | `200`, `OK` |
| `res.getBody()` | Body, as an object if it is JSON. `{ raw: true }` gives the text |
| `res.getHeader(name)`, `.getHeaders()` | One header, or all of them. `set-cookie` is a list |
| `res.getResponseTime()`, `.getSize()`, `.getUrl()` | Milliseconds, `{ header, body, total }` in bytes, last address after redirects |
| `res.getDataBuffer()` | The bytes received, as a `Buffer` |
| `res.setBody(value)` | Replace the body for the scripts that follow. The response on screen does not change |
| `res.status`, `.statusText`, `.headers`, `.body`, `.responseTime`, `.url` | The same as properties |
| `res(path, …filters)` | Search in the body. See below |
| `res.headerList.get(name)`, `.has(name)`, `.one(name)` | Value of a header, whether it exists, or `{ key, value }` |
| `res.headerList.all()`, `.count()`, `.idx(i)`, `.indexOf(name)`, `.toObject()`, `.toJSON()`, `.toString()` | The list, and other forms of it |
| `res.headerList.each(fn)`, `.map(fn)`, `.filter(fn)`, `.find(fn)`, `.reduce(fn, start)` | Go through the list |
| `res.headerList.add(header)`, `.upsert(header)`, `.remove(name)`, `.clear()`, `.populate(list)`, `.repopulate(list)`, `.assimilate(list, prune)` | Exist, but refuse: a received list does not change |

### Search in the body

<<< @/examples/scripts/tests-query.js

`[*]` takes every element, `..name` looks at every depth, `[?(@.price > 10)]` filters by one field, and `[?]` takes a function or an object given next.

## Tests

`test(name, function)` adds a result. `expect` and `assert` come from [Chai](https://www.chaijs.com/api/bdd/), with three more checks:

- `expect(res.body).to.be.json`
- `expect(res.body).to.have.jsonBody('address.city', 'Lyon')`
- `expect(res.body).to.have.jsonSchema(schema)`

## Also available

`console.log`, `.info`, `.debug`, `.warn` and `.error`, `setTimeout`, `setInterval` and their `clear…`, `require` and [the libraries](/scripts/libraries), `atob`, `btoa`, `Buffer`, `URL`, `URLSearchParams`.

## In Bruno, not here yet

Using one of these stops the script with an error that names it.

<!-- names: absent -->

| Name | What it is |
|---|---|
| `bru.getOauth2CredentialVar`, `bru.resetOauth2Credential` | Read a token of [the OAuth 2.0 form](/auth/oauth2) from a script |
| `bru.grpc`, `bru.utils` | gRPC calls, and various tools |
| `req.onFail` | Function called when a request fails |
| `crypto`, `path` | Node.js modules. For hashes and signatures, use `crypto-js` |
