---
title: Move from Postman to IamApi
description: Export a Postman collection, import it, check the report, and find the same features under their new names.
---
# Coming from Postman

Export your collection from Postman in format 2.1, then import the file. IamApi shows what it will create before writing anything, and you can undo the import.

1. In Postman, export the collection, and each environment you use.
2. In IamApi, choose **Import a file** on the first home screen. When a collection or a tab is already open, press <kbd>Ctrl</kbd> <kbd>K</kbd> and choose it there. Pick the collection.
3. Read the report. Each request is **Taken**, **In part** or **Left out**, with the reason.
4. Choose **Import** and the folder where the collection goes.
5. In the tree, right-click the collection, choose **Import a file here**, and import each environment.
6. Send one request to a test server and compare it with Postman.

[What the import takes, line by line](/postman/import)

Not decided yet? [What changes when you replace Postman](https://omniboxcreator.github.io/iamapi-desktop/postman-alternative.html)

## The same thing, another name

| In Postman | In IamApi |
|---|---|
| Collection in the cloud or in the application | A folder on your disk, one YAML file per request |
| Fork, pull request, workspace | [Git](/collections/git) and your usual code review |
| Environment | [Environment](/variables/environments), one file in `environments` |
| Current value of a variable | Secret variable, in [the vault](/vault/vault) |
| Postman Vault | [The vault](/vault/vault). `{{vault:name}}` becomes `{{vault_name}}` |
| Pre-request Script, Post-response | [Scripts](/scripts/running), **Before request** and **After response** |
| `pm.*` | `bru.*`, `req.*` and `res.*`, [translated by the import](/postman/scripts) |
| Visualizer | [A page made by a script](/scripts/recipes#show-a-table-or-a-page) |
| Collection Runner | [**Run…**](/collections/run) in the menu of a folder or a collection |
| Newman, Postman CLI | [The command](/help/command-line), also [in CI](/help/continuous-integration) |
| Console | **Results** for the logs of scripts, **Timeline** for the request that was sent |

## What works differently

- Scripts wait for your agreement. They run only after you allow them for a collection, and each server they contact must be accepted once. Your secrets stay under control even if a colleague changes a script.
- IamApi cannot read the values of Postman Vault. After the import, enter the `vault_…` variables yourself.
- A script variable stays in memory. `pm.environment.set` changes the value until the application closes. It is never written to a file.
- There is no monitor or mock server in this version. See [Known limits](/help/limits).
