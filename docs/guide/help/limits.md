---
description: What IamApi does not do yet, so you can decide before moving over.
---
# Known limits

IamApi is a preview. This page lists what is missing, so that you do not discover it halfway through a migration. The [roadmap](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/ROADMAP.md) gives the priorities, without dates.

## Requests

- HTTP only. GraphQL, gRPC and WebSocket requests are kept in their files but not sent. A response is shown once it is complete: server-sent events do not appear as they arrive.
- No HTTP/3, and no choice between HTTP/1.1 and HTTP/2.
- No export to curl or to a programming language.
- Responses are not kept after the application closes.
- SPARQL bodies are sent, but are edited in the text of the file.

## Collections

- One request at a time: no collection run, no data file, no schedule.
- No mock server, no monitoring, no generated documentation. Descriptions and saved examples stay in the files but are not shown.
- Git is not built in. Use your usual tool.
- Import from Postman and curl only. Insomnia, OpenAPI and the older `.bru` files of Bruno are not read.
- No form yet for `extends`, the proxy and the certificates of a collection, and some OAuth 2.0 fields: use the text of the file.

## Scripts

- A few functions of Bruno [are missing](/scripts/reference#in-bruno-not-here-yet).
- Values written by a script are not saved to files.
- Dates and numbers always follow the American format.

## Company networks

Windows proxies, PAC scripts, NTLM, Kerberos and client certificates are built and tested against servers made for this purpose. They have not been proven on a real company network yet. Certificates of the Windows store and smart cards are not supported.

## Secrets

- HashiCorp Vault, OpenBao and 1Password are read [by the command line only](/help/command-line). Other vaults named in the file format are not read.
- The vault cannot be shared. It opens on another computer only if a passphrase protects it.
- A proxy of a collection, an open session or an AWS profile, once accepted, stays accepted for this collection on this computer: there is no screen yet to withdraw it.

## Systems

- Windows x64 and Linux x64. No macOS, no ARM.
- The files are not signed.
- Only Ubuntu 24.04 is tested on Linux.
