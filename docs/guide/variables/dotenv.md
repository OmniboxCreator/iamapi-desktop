---
description: Read keys of a .env file in a request or a script, after your agreement.
---
# The `.env` file

Put a `.env` file at the root of the collection and use a key as `{{process.env.API_KEY}}`. In a script, call `bru.getProcessEnv('API_KEY')`.

<<< @/examples/dotenv.txt

<<< @/examples/uses-dotenv.yml

## Two questions

IamApi asks before reading a key, then before sending it to a server. Each answer covers one key, or one key and one server, until the application closes. A collection received from someone else can therefore not read your `.env` without you knowing.

The values are masked like the secrets of the vault.

## What the file can contain

- One `NAME=value` per line. `export` before the name is accepted.
- A name with letters, digits and `_`, which does not start with a digit.
- Quotes around the value: `"`, `'` or a backquote.
- Lines and ends of lines starting with `#` are comments. Put quotes around a value that contains `#`.

A value on several lines is not supported, and escapes such as `\n` stay as text. One line that cannot be read, or one key that is asked for and missing, stops the send: no key of the file is read. `$OTHER` inside a value stays as it is.

## What it does not do

- The environment variables of your system are never read: `{{process.env.PATH}}` has no value.
- Only the file named `.env` at the root of the collection is read.
- Do not commit it. IamApi adds `.env` to the [`.gitignore`](/collections/git#what-to-commit) of the collection, and does not touch a rule already there, `!.env` included. A file that Git already follows stays followed: remove it with `git rm --cached .env`.
- Prefer [the vault](/vault/vault), which is encrypted, unless other tools need this file.
