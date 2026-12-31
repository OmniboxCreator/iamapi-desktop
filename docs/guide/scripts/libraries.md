---
description: The JavaScript libraries built into IamApi scripts, what each one lacks, and how to load your own files.
---
# Libraries

Load a library with `require('name')`. They are built into IamApi: nothing is downloaded.

<!-- names: libraries -->

| Name | Use | What is missing |
|---|---|---|
| `ajv`, `ajv-formats` | Check data against a JSON schema. Also there as `Ajv` and `addFormats` | |
| `atob`, `btoa` | Base64. Also there without `require` | |
| `axios` | Send a request, with the same agreements as `bru.sendRequest`. Has `get`, `post`, `create` and similar | Interceptors, `defaults`, `postForm` and similar |
| `buffer` | Bytes. `Buffer` is also there without `require` | |
| `chai` | `expect` and `assert`, already there without `require` | |
| `cheerio` | Read HTML with selectors | |
| `crypto-js` | Hashes, HMAC, AES | |
| `jsonwebtoken` | Sign, check and read a JWT, with HMAC, RSA or EC keys. Also there as `jwt` | |
| `lodash` | Work with lists and objects | |
| `moment` | Dates. Also there without `require` | Languages other than English |
| `nanoid` | Short random identifiers. Also there without `require` | `customAlphabet` and the other functions |
| `node-fetch` | Send a request, with the same agreements | `Request`, `blob`, streams |
| `tv4` | Check data against an older JSON schema (draft 4) | |
| `url` | `URL` and `URLSearchParams`, also there without `require` | |
| `uuid` | `v4` and `validate` | The other versions |
| `xml2js` | Turn XML into objects | |

Using a missing function stops the script with an error that names it.

## Sign a JWT

<<< @/examples/scripts/before-jwt.js

With `RS256` or `ES256`, give the private key in PEM format, from a secret variable.

## Your own files and packages

`require('./lib/money.js')` loads a file of the collection, from its root. `.js`, `.cjs` and `.json` files are allowed, never a hidden file or a file outside the collection. A name that is not in the list above is searched in the `node_modules` folder of the collection; a package that needs Node.js itself, such as `fs`, does not work.

Both need the agreement **Also allow reading JS, CJS and JSON files in this collection, including node_modules**. `import` is not supported.

## Dates and languages

`toLocaleString('fr-FR')` and time zones have no effect: the result follows the American format, and the log says so. Use `moment` with an explicit format.
