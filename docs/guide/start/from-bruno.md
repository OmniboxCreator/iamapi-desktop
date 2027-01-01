---
title: Open a Bruno collection (OpenCollection YAML)
description: Open a Bruno collection in IamApi, keep using both, and know the differences.
---
# Coming from Bruno

Choose **Open a folder** (<kbd>Ctrl</kbd> <kbd>O</kbd>) and pick your collection. There is nothing to convert: IamApi reads and writes the same OpenCollection YAML files, those with an `opencollection.yml` at the root.

The older `.bru` format is not supported. In Bruno, convert the collection to YAML first.

You can keep both tools on the same folder. IamApi only changes the lines you touch: comments, order and unknown fields of the file stay.

## What IamApi does not send yet

Collections with GraphQL, gRPC or WebSocket requests open normally. These requests stay in the tree and in their files, but only HTTP requests can be sent.

## What differs

| Subject | In IamApi |
|---|---|
| Secret variables | In an encrypted [vault](/vault/vault) on this computer. Enter them once: those of Bruno are not read |
| A secret and a new server | [IamApi asks](/vault/servers) before a secret goes to a server not yet accepted for it. The first server of a collection is accepted without a question |
| Scripts | [Off until you allow them](/scripts/running) for a collection. Each server they contact must be accepted |
| `extends` in an environment | Followed. Variables come from the parent when they are missing |
| `followRedirects`, `timeout` and other settings | Also inherited from the folder and the collection |
| Authentication after a redirect to another server | Not sent, unless `forwardAuthorizationHeader` is `true` |
| Address such as `/a/../b` | Sent as written |
| `.env` | [Each key needs your agreement](/variables/dotenv) |
| Assertion on an expression | Paths only, such as `res.body.items[0].id`. Any JavaScript goes in a test |
| [Running a folder](/collections/run) | Subfolders are included. An unknown `setNextRequest` fails the run. An error status that no test checks is pointed out. Reports leave out headers and bodies unless you ask for them |
| `bru run` | [`iamapi-cli run`](/help/command-line), with a few [other option names](/help/command-line#options) |
| Values set by a script | They stay in memory, whatever the scope. Only a secret can be kept, with `bru.setSecretVar` |

Negotiate (Kerberos) does not exist in Bruno. IamApi writes it as NTLM with the domain `negotiate:`, which Bruno keeps but cannot use.

[The list of script functions](/scripts/reference) also names the few that exist in Bruno and not yet here.
