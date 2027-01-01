---
title: Command line to run API requests and tests
description: Install the iamapi-cli command to send a request, or run a folder or a whole collection with its tests, from a terminal or in continuous integration.
---
# Command line

`iamapi-cli` sends one request, or plays a folder or a whole collection, with its environment, secrets, scripts and tests. It is a program of its own, on Windows x64 and Linux x64: it does not need the application, and opens no window. The `iamapi` command, which the Linux package and Scoop add, is the application.

## Install

Download the archive of your system and `SHA256SUMS.txt` from [the releases page](https://github.com/OmniboxCreator/iamapi-desktop/releases), in the same version. Put both in the same folder.

On Linux, with glibc 2.28 or later (Debian 11, Ubuntu 20.04, Red Hat 8 or newer, not Alpine):

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
tar -xzf iamapi-cli-*-linux-x64.tar.gz iamapi-cli
./iamapi-cli --help
```

On Windows, in PowerShell. The first command must answer `True`:

```powershell
Select-String -Quiet -Path SHA256SUMS.txt -Pattern (Get-FileHash .\iamapi-cli-*-windows-x64.zip).Hash
Expand-Archive .\iamapi-cli-*-windows-x64.zip -DestinationPath iamapi-cli
.\iamapi-cli\iamapi-cli.exe --help
```

Move the program to a folder of your `PATH` to run it from anywhere. To install it in a pipeline or a container, see [Continuous integration](/help/continuous-integration).

To build it yourself, you need Rust 1.99 or later: run `cargo build --release -p iamapi-cli` in the source code. The program is then `target/release/iamapi`.

## Send a request

```sh
iamapi-cli run "Customers/List customers.yml" --env Local --scripts --fail
```

The body goes to standard output, everything else to standard error, with secrets masked. The [exit code](#exit-codes) says what happened.

The command never asks for an agreement: when one is needed, it stops and says which option to add. In a terminal, it only asks for a missing value: the passphrase of the vault, or a `{{?name}}` variable. OAuth 2.0 tokens and cookies are not kept from one run to the next.

## Play a folder or a collection

```sh
iamapi-cli run . --env Local --scripts
iamapi-cli run Customers --env Local --scripts --bail --reporter-junit report.xml
```

Give a folder, the folder of the collection (`.`), or several paths of the same collection. Requests play in the order of the application, subfolders included. Cookies, and variables written by scripts, go from one request to the next. A script can change what comes next with `bru.runner.setNextRequest`.

Each finished request has its line, with its failed checks below. A Windows console shows `√` and `×` in place of `✓` and `✗`. Then comes the summary:

```text
✓ GET Customers/List customers · 200 · 12 ms · Tests 2/2
✗ POST Customers/Create a customer · 400 · 9 ms · Tests 0/1
    ✗ the customer is created
      AssertionError: expected 400 to equal 201 (Customers/Create a customer.yml:2:25)
✓ GET Customers/Read a customer · 404 · 7 ms

Run failed · Shop / Customers · Local
Passed 2 · Failed 1 · Skipped 0 · Not run 0 · Tests 2/3 · 64 ms
Error responses (400 or above) that no test checks: 1. To count them as failures: --fail.
```

Without `--scripts`, no test runs, and the summary says it. A run where nothing was played is a failure. So is a script that asks for a next request that does not exist.

When an agreement is missing, nothing else leaves. When a secret has no value, its request fails and the others play.

## Repeat with data

`--iteration-count 3` plays everything three times. `--data` plays everything once per row of a `.csv` file, or per object of a `.json` list:

<<< @/examples/series/customers.csv

Each column is a variable, here `{{id}}`. A script reads the whole row with `bru.runner.iterationData`:

<<< @/examples/series/look-up.yml

```sh
iamapi-cli run look-up.yml --env Local --scripts --data customers.csv --parallel 2
```

Values of a CSV file are texts. Those of a JSON file keep their type.

An iteration goes on with the cookies and variables of the one before. With `--parallel`, several iterations play at the same time and each one starts without any.

## Write reports

`--reporter-junit` writes the format that continuous integration tools read, `--reporter-html` a page to open in a browser, `--reporter-json` a file for your own programs. You can ask for all three. They are written even if you stop the run with <kbd>Ctrl</kbd>+<kbd>C</kbd>.

A report holds addresses, statuses, durations, checks and errors, with known secrets masked. `--reporter-details` adds headers and bodies, cut beyond 64 KiB.

::: warning Before you share a detailed report
A response can hold a value that nothing declares secret, such as a token the server has just made. Read the report first.
:::

[In continuous integration](/help/continuous-integration) there is no vault to open. Give each secret with `--var`, and say where it may go:

```sh
iamapi-cli run . --env Staging --scripts --var apiKey="$API_KEY" \
  --allow-host https://staging.example.org --reporter-junit report.xml
```

## Options

<!-- names: options -->

| Option | Effect |
|---|---|
| `--env <name>` | Environment |
| `--var <name>=<value>` | Variable, stronger than those of the files. Can be repeated |
| `--globals <JSON>` | Global variables, as a JSON object |
| `--scripts` | Runs scripts and checks. Only for a collection you trust |
| `--script-modules` | With `--scripts`, lets them read the JS, CJS and JSON files of the collection |
| `--allow-host <scheme://host:port>` | Lets the secrets of the request, and its OAuth 2.0 token, go to this server |
| `--allow-proxy <host:port>` | Accepts the proxy of the collection |
| `--allow-dotenv <name>` | Lets the request read this key of `.env` |
| `--allow-secret-write <name>` | Lets scripts change this secret |
| `--allow-session <scheme://host:port>` | Lets this server ask for the session open on this computer |
| `--allow-aws-profile <profile>@<scheme://host:port>` | Signs for this server with this AWS profile |
| `--allow-vault <name>` | Lets the environment read its external secrets from this vault |
| `--insecure` | Accepts an invalid certificate |
| `--output <file>` | Writes the body of a single request to a file |
| `--fail` | Counts a status of 400 or more as a failure |
| `-v` | Shows the headers and the proxy |
| `--with <file.json>`, `--timeout <seconds>` | For `iamapi-cli script` only, see below |
| `-h`, `--help` | Help |

These ones are for a run of several requests. With `--iteration-count`, `--data` or a report, a single request becomes one.

<!-- names: options -->

| Option | Effect |
|---|---|
| `--tags <a,b>` | Only plays requests with one of these tags, their own or the one of a folder |
| `--exclude-tags <a,b>` | Leaves out requests with one of these tags, even if `--tags` keeps them |
| `--tests-only` | With `--scripts`, only plays requests that have a test or a check |
| `--no-subfolders` | Leaves subfolders out |
| `--iteration-count <n>` | Plays everything `n` times, 10,000 at most |
| `--data <file>` | Plays everything once per row of a `.csv` or `.json` file |
| `--parallel <n>` | Plays `n` iterations at the same time, 20 at most |
| `--delay <ms>` | Waits between two requests, even from one iteration to the next |
| `--bail` | Stops at the first failure |
| `--reporter-json <file>`, `--reporter-junit <file>`, `--reporter-html <file>` | Writes a report. Can be used together |
| `--reporter-details` | Adds headers and bodies to the reports |

[In the application](/collections/run), the same choices are in the **Options** of the **Run** panel.

If you come from `bru run`: subfolders are included without `-r`, `--data` replaces `--csv-file-path` and `--json-file-path`, `--var` replaces `--env-var`, `--parallel` takes a number, and reports leave out headers and bodies unless you ask for them.

The command opens the vault of the application. If a passphrase protects it, give it in `IAMAPI_PASSPHRASE`, or the command asks for it.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Everything passed |
| `1` | A request, a test or a script failed, or nothing was played |
| `2` | The command line is not right: unknown option, options that do not go together, file that cannot be written |
| `3` | A file or the collection cannot be read |
| `4` | The environment does not exist |
| `5` | The data file cannot be read |
| `6` | An agreement or a secret is missing. The message names it |
| `130` | You stopped the command, or left a question without an answer |

If several reasons apply to a run, the highest code wins. An unreadable file among those of a folder only fails its own request.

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
