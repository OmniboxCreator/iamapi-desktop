---
title: NTLM, Kerberos and Digest authentication
description: Send a request to an API that asks for NTLM, Kerberos (Negotiate) or Digest, with an account or with the session open on this computer.
---
# Digest, NTLM and Kerberos

With these methods, the server first refuses the request and asks for a proof. IamApi answers by itself: you see one response, and the **Timeline** says which method was used.

::: warning Not tested on a real company network
NTLM and Kerberos are tested on a Windows test domain: a domain controller, a site and proxies that require the session, a Windows 10 computer joined to it and a Linux computer with `kinit`. They are not tested on a real company network yet. If something fails, [tell us](https://github.com/OmniboxCreator/iamapi-desktop/issues) with fictional names.
:::

## Digest

Enter a username and password. MD5, SHA-256 and SHA-512-256 are supported, with or without `-sess`.

## NTLM

Enter a username, a password and, if needed, a domain. The account can also be written `DOMAIN\name`.

On Windows, leave the name and password empty to use the session open on this computer. On Linux, NTLM always needs an account.

## Negotiate (Kerberos)

With no name and no password, IamApi uses the Windows session or, on Linux, the ticket obtained with `kinit`. Otherwise write the account as `DOMAIN\name` or `name@domain`.

- On Linux, the MIT Kerberos library is needed: package `libgssapi-krb5-2` on Debian and Ubuntu, `krb5-libs` on Fedora.
- On Linux, write the full name of the domain: `WORKSHOP.EXAMPLE\ada` or `ada@WORKSHOP.EXAMPLE`. Its short name, `WORKSHOP\ada`, is enough on Windows only.
- Use the name under which the server is registered in the domain. An IP address or an alias is often refused.
- On Windows, if no Kerberos ticket is available, the system may use NTLM instead. The response says so.

Bruno has no such type. IamApi writes it in a form that Bruno keeps:

<<< @/examples/auth/negotiate.yml

### What a refusal means

| What you read | What happens |
|---|---|
| The clock of this computer is too far off | Kerberos allows a difference of five minutes. Set the clock right. If the message stays on Windows, run `klist purge`: the session keeps tickets taken at the wrong time |
| The server refuses the Kerberos ticket of this account | The service name (SPN) `HTTP/server` is registered on an account other than the server’s, or its key has changed. Check with the person who runs it |
| Kerberos does not know the service | This name has no SPN. Use the registered name. On Windows, the system tries NTLM instead, and the response says so |
| Account locked or disabled, or password to change | Linux says so. Windows often returns a plain 401, as for a wrong password |

## Your session is asked for, never given silently

A malicious server could use your session to pass for you. Before presenting it to a server for the first time, IamApi asks. The agreement covers this server only, and `http` and `https` separately. It is remembered for this collection on this computer, and you can [remove it](/vault/servers#review-and-remove) at any time.

## Body and connection

Until the server has accepted you, IamApi announces the body without sending it, and most servers then receive it once. Some ask for it at once and receive it twice; the request itself runs only once.

NTLM needs the whole exchange on one connection. A device in between that cuts it makes the authentication fail.
