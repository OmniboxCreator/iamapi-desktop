---
description: Where IamApi keeps settings, drafts, secrets and logs, what goes over the network, and how to back up or erase everything.
---
# Data and privacy

Your collections stay where you put them. Everything else is in one folder on your computer. There is no account, no telemetry and no synchronization.

## Where the files are

| System | Data folder |
|---|---|
| Windows | `%LOCALAPPDATA%\IamApi` |
| Linux | `~/.local/share/iamapi`, or `$XDG_DATA_HOME/iamapi` |
| Portable | `iamapi-data`, next to the program |

**Settings → About** shows the exact path. The folder can be read by your account only.

| File | Content |
|---|---|
| `coffre.bin` | [The vault](/vault/vault), encrypted, with the servers accepted for each secret |
| `iamapi.sqlite` | Open tabs, drafts, list of collections, protected environments, and what you accepted for each collection: files, certificates, proxies, servers of scripts, sessions, AWS profiles, requests whose certificate is not checked |
| `reglages.json` | Settings, global variables included, in plain text |
| `journal.txt` | Log of errors, without secrets or content of requests. 1 MiB at most |
| `reponses` | Responses of the session, erased when the application closes |
| `webview` | Working files of the component that draws the window |

A draft never contains a secret in clear. A value you typed and that is not yet in the vault stays in memory: IamApi warns you before it closes.

## What goes over the network

IamApi contacts a server only when you ask it to:

- the server of a request you send, and those it redirects to;
- the OAuth 2.0 server of this request, and the servers contacted by its scripts, once accepted;
- the proxy, and the address of its configuration script, when sending;
- GitHub Pages, when you choose **Check now**. Only the number of the latest version is read, by a direct connection, without your proxy. Your version is not sent.

The links to the project open in your browser. The window itself has no access to the network.

Requests carry `User-Agent: IamApi/` and the version. You can [change or remove it](/requests/build#headers).

## Back up

1. Close IamApi.
2. Copy your collections, unless Git already does it.
3. Copy the data folder.

The key of the vault is in the keyring of your system: on another computer, `coffre.bin` does not open, and you enter the secrets again. A vault protected by a passphrase opens there with it.

## Erase everything

Close IamApi and delete the data folder. Then delete the entry named `IamApi` in Credential Manager (Windows) or in your keyring (Linux). Your collections are not touched.
