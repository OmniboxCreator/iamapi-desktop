---
description: The most common errors of IamApi, what they mean and what to do.
---
# Troubleshooting

When a request fails, IamApi says at which step it stopped, whether something was sent, and what to do. **Copy the details** gives a text you can send to a colleague: secrets are masked in it, but not the names of your servers.

## No connection

| Message | What to do |
|---|---|
| The host was not found | Check the name in the address, then your network or VPN |
| The host refuses the connection on a port | The server is not started, or the port is wrong |
| Timeout exceeded | The step is named. For a slow server, raise the **Time limit** in the settings of the request |
| The host does not speak HTTPS on this port | Try `http://` |
| The port expects TLS | Use `https://` |
| The proxy cannot be reached | Open **Settings → Proxy**. Behind a company network, check the VPN too |

A server in a container or in WSL is often reached by another address than `localhost`. Try the address of its machine.

## Certificate refused

The message gives the reason. An unknown authority is usually the one of your company: see [Certificates](/network/certificates).

## Nothing is sent, and there is no error

- A variable has no value: IamApi waits for one.
- A question is open behind the window: a server, a file or a proxy to accept.
- The environment is protected: confirm the write.

## Scripts and tests do not run

- The box **Run the scripts and tests of “…” until the application closes** must be ticked again each time you open IamApi.
- The request must be saved in a collection.
- After an import from Postman, a script with a call that has no equivalent is [kept as a comment](/postman/scripts#when-a-call-has-no-equivalent).
- A refused server stops the whole send. Send again to get the question back.

## The vault does not open

- On Linux, start or unlock your keyring, then choose **Try the keyring again**. Without a keyring, IamApi offers a passphrase.
- If the key is no longer in the keyring, after a reinstallation for example, the old secrets cannot be read. Move `coffre.bin` out of [the data folder](/help/data) and enter them again.

## OAuth 2.0

| Reason | What to check |
|---|---|
| `invalid_client` | Client ID and secret, then **Client sent in**: try the other choice |
| `invalid_grant` | The code or the password is wrong or expired. Get a token again |
| `invalid_scope` | A right in **Scope** that this client may not ask for |
| `unauthorized_client`, `unsupported_grant_type` | This flow is not allowed for this client on the server |
| Address refused by the provider | The **Callback URL** must be the same on both sides, port included |
| Nothing came back from the browser | Consent not given within five minutes, or a browser on another computer |

## 401 with NTLM or Kerberos

Use the full name of the server, not its IP address. Check the clock: Kerberos allows a difference of five minutes. On Linux, run `klist` to see your ticket. See [Digest, NTLM and Kerberos](/auth/digest-ntlm-kerberos).

## A file cannot be read

The message gives the line. Choose **Open the text**, fix it and save. After a Git merge, look for lines that start with `<<<<<<<`.

## The window stays blank on Linux

Close it and start it with another rendering mode, from 1 to 3:

```sh
iamapi --rendu 2
```

IamApi tries the next mode by itself after a start that failed.

## IamApi says it is already open

Only one window can use a data folder. Look for it in the task bar. If there is none, wait a few seconds after a crash and start again.

## Report a problem

The file `journal.txt` in [the data folder](/help/data) holds the errors of the application. [Open an issue](https://github.com/OmniboxCreator/iamapi-desktop/issues/new/choose) with the steps and fictional data. For a security problem, use the [private report](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/SECURITY.md).
