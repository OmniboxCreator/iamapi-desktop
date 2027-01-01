---
title: Encrypted vault for API keys and tokens
description: Keep passwords, tokens and keys in the encrypted vault of this computer, never in the files of a collection.
---
# The vault

Passwords, tokens and keys go to an encrypted file on your computer. The collection keeps only the name of the variable, so it can be shared.

## Store a secret

- In an authentication field, type the value and press <kbd>Enter</kbd>. IamApi puts it in the vault, creates a secret variable in the active environment, or in the collection if there is none, and writes its name in the field: `{{token}}` for a bearer token, `{{password}}` for a password.
- In the list of variables, press the padlock of the row, then type the value.
- When a value is missing, tick **This is a secret: keep it in the vault** in the question that appears.

An ordinary variable can move to the vault later, with the same padlock. If its value was already committed to Git, the history still shows it: change it on the server too.

Next to a secret, you can show it, copy it without showing it, replace it or forget it.

## A secret belongs to a place

The same name can have one value per environment, folder, request or collection. This is how `apiKey` has one value in staging and another in production.

A secret also belongs to the collection. A copy of the folder does not get it before you [answer a question](/collections/git#two-copies-of-the-same-repository).

## How it is protected

The file is encrypted with XChaCha20-Poly1305. Its key is kept by your system: Credential Manager on Windows, or the keyring (Secret Service) on Linux.

If your system has no keyring, IamApi offers a passphrase. It is asked once each time you open IamApi, when a secret is first needed. A forgotten passphrase cannot be recovered: the secrets would have to be entered again.

Secrets are masked in responses, logs of scripts and error messages. IamApi asks before sending one [to a new server](/vault/servers).

Anyone who uses your session on this computer can open IamApi and see them. The vault protects your files and your repository, not an unlocked computer.

## Limits

- The vault opens only on this computer, with your account. It is not a way to share secrets: use the tool of your company.
- A secret from HashiCorp Vault or 1Password is not read by the application. See [Command line](/help/command-line).
- A cookie, a token received by OAuth 2.0 and a value set by a script stay in memory. They go away when IamApi closes.
