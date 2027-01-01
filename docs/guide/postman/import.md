---
title: Import a Postman collection or environment
description: What IamApi takes from a Postman collection or environment, what it leaves out, and how to read the report.
---
# Import from Postman

IamApi reads collections in format 2.0 and 2.1, environments and global variables. It shows a report first, and writes nothing until you choose **Import**.

In Postman, export each collection and each environment on its own. The archive of a whole account and collections in format 1 are refused, with a message that says what to do.

## Read the report

| Status | Meaning |
|---|---|
| **Taken** | Everything was converted |
| **In part** | The request was created, with something missing. The reason is written under it |
| **Left out** | Nothing was created for this item |

Nothing is lost in silence: every item of the file has its line.

## What is taken

- Folders, requests, descriptions, saved examples (kept in the files, not shown yet).
- Address, parameters, path variables, headers, body, including rows that are switched off.
- Authentication: Basic, Bearer, API key, OAuth 2.0, Digest, NTLM, AWS v4, OAuth 1.0, Akamai EdgeGrid.
- Variables of the collection, environments and global variables. Global variables become an environment.
- Scripts, with their `pm.*` calls translated. See [Postman scripts](/postman/scripts).
- Redirect and encoding settings.

## Where secrets go

Passwords, tokens and keys found in the file go to [the vault](/vault/vault) as soon as you import, wherever they were: authentication, headers, variables, bodies or scripts. The collection only keeps their names. The report lists them.

The original file still holds them in clear. Delete it once the import is right.

IamApi cannot read the values of Postman Vault. `{{vault:key}}` becomes `{{vault_key}}`, a secret variable that you fill in. The report names them.

## What to check or do by hand

| In Postman | After the import |
|---|---|
| Attached files | The path comes from another computer: choose the file again |
| GraphQL requests | Kept in the files, but they cannot be sent |
| Hawk, JWT Bearer, ASAP | Left out. The report says so on each request |
| Certificate check turned off | On again. Turn it off [for this request, on this computer](/network/certificates) |
| Certificates and proxy | Not in the exported file. Add them in the settings |
| Generated values such as `{{$randomCity}}` | Those that IamApi does not have are named in the report |
| Body of a GET that Postman did not send | Left out |

## Undo

**Undo the import** removes what was created, until the next import or until IamApi closes. The files go to the trash. What you changed since then is kept.

## Import into an existing collection

Right-click a collection or a folder and choose **Import a file here**. Nothing is replaced: a name already taken gives another one.

The largest file accepted is 64 MiB, with 50,000 requests and folders.
