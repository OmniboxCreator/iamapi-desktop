---
title: Share API collections with Git
description: Share a collection through Git - what to commit, how secrets stay out, conflicts, clones and changed scripts.
---
# Work with Git

Put the collection in a repository, next to the code of the API, and commit it like any other file. IamApi does not run Git for you: use your usual tool.

## What to commit

| File | Commit it? |
|---|---|
| `opencollection.yml`, `folder.yml`, requests, `environments/*.yml` | Yes |
| `iamapi.json` | Yes. IamApi creates it with the collection, or later if it was made elsewhere. It holds an identifier, not a secret |
| `.gitignore` | Yes. IamApi puts `.env` in it when it creates the collection, and with the first secret of a collection made elsewhere |
| `.env`, `node_modules` | No. Add `node_modules` to your `.gitignore` yourself |

A secret variable is written with its name only. The value stays in [the vault](/vault/vault) of each computer:

<<< @/examples/shop/environments/Local.yml

IamApi refuses to save a password typed in clear in an authentication field. An ordinary variable or a body is saved as you wrote it: read the diff before you share it, above all after an import.

## When a colleague opens the collection

They choose **Open a folder**, pick an environment and send. Secret variables have no value yet on their computer, so IamApi asks for each one, and keeps it in their own vault.

## When files change

IamApi watches the folder. After a `git pull` or a branch change, the tree and the open tabs update by themselves.

If a file changed on the disk while you were editing it, a banner says so. Nothing is overwritten:

- **Compare** shows both versions;
- **Keep my version** replaces the one on the disk at the next save;
- **Take the one on disk** drops your changes.

If a script you had allowed was changed by the pull, IamApi lists the files and asks before running it again.

On Linux, changes made by another computer on a network share are not announced. Close and open the collection to see them.

## Two copies of the same repository

If you open a second clone, a copy or another branch in a separate folder, IamApi sees the same `iamapi.json` twice. It keeps the secrets closed in the new folder and asks:

- **Both share their secrets**, for two clones or two branches of the same project;
- **It is a separate copy**, which gets its own identity and no secret. `iamapi.json` changes;
- **I moved it from**, offered when the first folder can no longer be read: moved, renamed or unplugged.

Everything else works while you decide.
