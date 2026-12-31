---
description: Compile the iamapi command yourself to send a request and play its tests from a terminal, with external vaults.
---
# Command line (compile it yourself)

::: warning Not in the download
The files of the releases hold the application only. The command below exists in the source code: you must compile it. On Linux, the `iamapi` command of the package opens the application, it is not this one.
:::

The command sends one request of a collection, with its environment, secrets, scripts and tests. It does not run a whole collection.

## Compile

You need Rust 1.99 or later and the build tools of your system.

```sh
git clone https://github.com/OmniboxCreator/iamapi-desktop
cd iamapi-desktop
cargo build --release -p iamapi-cli
```

The program is `target/release/iamapi`. On Linux, the package of the application already uses this name. So copy the program as `iamapi-cli` into a folder of your `PATH`, and run it from the folder of the collection.

## Send a request

```sh
iamapi-cli run "Customers/List customers.yml" --env Local --scripts --fail
```

The body goes to standard output, everything else to standard error, with secrets masked. The exit code is `0` if a response arrived and every check passed, `1` for a failure, `2` for a wrong option, file or environment.

The command never asks for an agreement: when one is needed, it stops and says which option to add. In a terminal, it only asks for a missing value: the passphrase of the vault, or a `{{?name}}` variable. OAuth 2.0 tokens and cookies are not kept from one run to the next.

## Options

<!-- names: options -->

| Option | Effect |
|---|---|
| `--env <name>` | Environment |
| `--var <name>=<value>` | Variable, stronger than those of the files. Can be repeated |
| `--globals <JSON>` | Global variables, as a JSON object |
| `--scripts` | Runs scripts and checks. Only for a collection you trust |
| `--script-modules` | With `--scripts`, lets them read the JS, CJS and JSON files of the collection |
| `--allow-host <scheme://host:port>` | Lets the secrets of the request go to this server |
| `--allow-proxy <host:port>` | Accepts the proxy of the collection |
| `--allow-dotenv <name>` | Lets the request read this key of `.env` |
| `--allow-secret-write <name>` | Lets scripts change this secret |
| `--allow-session <scheme://host:port>` | Lets this server ask for the session open on this computer |
| `--allow-aws-profile <profile>@<scheme://host:port>` | Signs for this server with this AWS profile |
| `--allow-vault <name>` | Lets the environment read its external secrets from this vault |
| `--insecure` | Accepts an invalid certificate |
| `--output <file>` | Writes the body to a file |
| `--fail` | Fails if the status is 400 or more |
| `-v` | Shows the headers and the proxy |
| `--with <file.json>`, `--timeout <seconds>` | For `iamapi-cli script` only, see below |
| `-h`, `--help` | Help |

The command opens the vault of the application. If a passphrase protects it, give it in `IAMAPI_PASSPHRASE`, or the command asks for it.

## Read an external vault

The command reads HashiCorp Vault, OpenBao (KV engine) and 1Password. The application does not yet: it says so when a request needs such a secret.

The environment names the places, never the values:

<<< @/examples/external-secrets.yml

A request then uses `{{payment.key}}`, where `key` is a key of the secret.

```sh
export VAULT_ADDR=https://vault.example:8200
iamapi-cli run pay.yml --env Production --allow-vault https://vault.example:8200
```

`VAULT_TOKEN` and `VAULT_NAMESPACE` are read too. For 1Password, set `OP_SERVICE_ACCOUNT_TOKEN` and add `--allow-vault 1password`; the `op` program must be installed.

## Try a script alone

`iamapi-cli script file.js` plays a script with an empty request, and prints its log. `--with` gives a JSON file with a sample request, response and variables.
