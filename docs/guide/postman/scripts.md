---
title: Postman scripts, from pm.* to bru.*
description: Which pm.* calls the import translates, what the script becomes, and how to adapt the others.
---
# Postman scripts

The import keeps your JavaScript and replaces only the calls that belong to Postman. This script:

<<< @/examples/postman/tests.js

becomes:

<<< @/examples/postman/translated.js

A script that asks for a token before the request is translated too:

<<< @/examples/postman/pre-request.js

Short functions such as `pmJson` are written at the top of the script when no single call does the same thing. The script runs once you [allow the scripts of the collection](/scripts/running).

## When a call has no equivalent

The whole script is kept as a comment. Its first line names the calls to adapt, and so does the report. Nothing is guessed: a script that would do something else than in Postman does not run.

1. Open the **Scripts** panel of the request.
2. Replace the named calls, with the help of [the reference](/scripts/reference).
3. Remove the `//` marks and send to a test server.

A script is also kept as a comment when its JavaScript cannot be read, or when a secret value could not be taken out of it safely.

## Translated calls

<!-- names: postman -->

| In Postman | Becomes |
|---|---|
| `pm.environment.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn`, `.name` | `bru.getEnvVar` and similar, `bru.interpolate`, `bru.getEnvName` |
| `pm.collectionVariables.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn` | `bru.getCollectionVar` and similar |
| `pm.globals.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn` | `bru.getGlobalEnvVar` and similar |
| `pm.variables.get(name)`, `.set`, `.unset`, `.has`, `.clear`, `.toObject`, `.toJSON`, `.replaceIn` | The closest value; `.set` writes `bru.setVar` |
| `pm.iterationData.get(name)`, `.has`, `.unset`, `.toObject`, `.toJSON` | `bru.runner.iterationData`, empty when you send one request |
| `pm.request.url`, `pm.request.method`, `pm.request.body.raw` | `req`. They can also be assigned before the request |
| `pm.request.url.toString()`, `.getHost`, `.getPath`, `.getQueryString` | `req.getUrl`, `req.getHost` and similar |
| `pm.request.url.query`, `pm.request.url.query.add(item)`, `.append`, `.prepend`, `.insert`, `.insertAfter`, `.upsert`, `.remove`, `.clear`, `.populate`, `.repopulate`, `.assimilate`, `.get`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.indexOf`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject`, `.toJSON`, `.toString` | A small function added to the script, which reads and rewrites the address |
| `pm.request.addQueryParams(list)`, `.removeQueryParams`, `pm.request.url.addQueryParams(list)`, `.removeQueryParams` | The same function |
| `pm.request.headers.get(name)`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.indexOf`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject`, `.add`, `.upsert`, `.remove` | `req.getHeader`, `req.headerList`. `.remove` only before the request |
| `pm.response.code`, `.status`, `.reason()`, `.responseTime`, `.responseSize`, `.size()`, `.text()`, `.json()` | `res` |
| `pm.response.headers.get(name)`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.indexOf`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject` | The headers as the server wrote them |
| `pm.cookies.get(name)`, `.has`, `.one`, `.all`, `.count`, `.idx`, `.each`, `.map`, `.filter`, `.find`, `.reduce`, `.toObject`, `.jar()` | `bru.cookies`. The jar keeps the functions of Postman |
| `pm.sendRequest(request, callback)` | `bru.sendRequest`. Like Postman, 4xx and 5xx are not errors. File fields are not supported |
| `pm.test(name, fn)`, `pm.expect(value)` | `test`, `expect`. A test with `done` waits for it |
| `pm.info.requestName`, `.requestId`, `.eventName`, `.iteration`, `.iterationCount` | `req.getName`, or the value itself |
| `pm.execution.skipRequest()`, `.setNextRequest(name)` | `bru.runner`. `.setNextRequest` takes a name, not an identifier |
| `pm.execution.runRequest(id)` | `bru.runRequest`, but you must replace the identifier: see below |
| `pm.vault.get(name)`, `.set`, `.unset` | `bru.getSecretVar('vault_…')` and similar |
| `pm.visualizer.set(template, data)`, `.clear()` | `bru.visualize`. **Open the page** shows it |
| `pm.require(name)` | `require`, for the libraries below |

An unknown option of `pm.sendRequest`, or an unusual way of writing a call, is also reported instead of being translated.

## Checks of the response

They also work with `.not`, and written `pm.expect(pm.response).to…`.

<!-- names: postman-checks -->

| In Postman | Meaning |
|---|---|
| `pm.response.to.have.status(200)`, `.header(name, value)`, `.body(text)`, `.jsonBody(path, value)`, `.jsonSchema(schema)` | A number is the code, a text the reason |
| `pm.response.to.be.ok`, `.accepted`, `.withoutContent` | 200, 202, 204 |
| `pm.response.to.be.badRequest`, `.unauthorized`, `.unauthorised`, `.forbidden`, `.notFound`, `.notAcceptable`, `.rateLimited` | 400, 401, 403, 404, 406, 429 |
| `pm.response.to.be.info`, `.success`, `.redirection`, `.clientError`, `.serverError`, `.error` | 1xx, 2xx, 3xx, 4xx, 5xx, and 4xx or 5xx |
| `pm.response.to.be.json`, `.withBody` | Body in JSON, body not empty |
| `pm.response.to.have.responseTime` | Followed by a comparison: `.below(500)` |

## Older scripts

<!-- names: postman-former -->

| In Postman | Meaning |
|---|---|
| `postman.setEnvironmentVariable(name, value)`, `.getEnvironmentVariable`, `.clearEnvironmentVariable`, `.clearEnvironmentVariables` | Variables of the environment |
| `postman.setGlobalVariable(name, value)`, `.getGlobalVariable`, `.clearGlobalVariable`, `.clearGlobalVariables` | Global variables |
| `postman.getResponseHeader(name)`, `.getResponseCookie(name)` | Header or cookie received |
| `postman.setNextRequest(name)` | The next request of a run, by its name |

<!-- names: postman-older -->

| Variable | Meaning |
|---|---|
| `tests['name'] = true` | A test |
| `responseBody`, `responseCode.code`, `responseTime`, `responseHeaders['X-Id']`, `responseCookies` | The response |
| `environment['name']`, `globals['name']`, `data['name']` | Variables |
| `request.url`, `iteration` | The request, the iteration |

`xml2Json` has no equivalent. Use `require('xml2js')`.

## Libraries

`require` and `pm.require` work for these names. Another one is reported.

<!-- names: postman-libraries -->

| Name |
|---|
| `ajv`, `atob`, `btoa`, `buffer`, `chai`, `cheerio`, `crypto-js`, `lodash`, `moment`, `tv4`, `url`, `uuid`, `xml2js` |

`CryptoJS`, `_`, `cheerio` and `tv4`, which Postman gives without `require`, are loaded by the script.

## `pm.execution.runRequest`

The exported file does not say which request the identifier stands for. In the script, replace it with the path of the request in the collection, such as `'Customers/Read a customer'`, then remove the `//` marks.

## What differs from Postman

- Variables written by a script stay in memory until IamApi closes.
- The first request to each server asks for your agreement.
- A `pm.sendRequest` on its own line waits for its answer before the request leaves.
