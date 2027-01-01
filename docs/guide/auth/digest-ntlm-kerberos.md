---
title: NTLM, Kerberos and Digest authentication
description: Send a request to an API that asks for NTLM, Kerberos (Negotiate) or Digest, with an account or with the session open on this computer.
---
# Digest, NTLM and Kerberos

With these methods, the server first refuses the request and asks for a proof. IamApi answers by itself: you see one response, and the **Timeline** says which method was used.

::: warning Not tested on a real company network
NTLM and Kerberos are tested against servers made for this purpose, not yet on a real Windows domain. If something fails, [tell us](https://github.com/OmniboxCreator/iamapi-desktop/issues) with fictional names.
:::

## Digest

Enter a username and password. MD5, SHA-256 and SHA-512-256 are supported, with or without `-sess`.

## NTLM

Enter a username, a password and, if needed, a domain. The account can also be written `DOMAIN\name`.

On Windows, leave the name and password empty to use the session open on this computer. On Linux, NTLM always needs an account.

## Negotiate (Kerberos)

With no name and no password, IamApi uses the Windows session or, on Linux, the ticket obtained with `kinit`. Otherwise write the account as `DOMAIN\name` or `name@domain`.

- On Linux, the MIT Kerberos library is needed: package `libgssapi-krb5-2` on Debian and Ubuntu, `krb5-libs` on Fedora.
- Use the name under which the server is registered in the domain. An IP address or an alias is often refused.
- On Windows, if no Kerberos ticket is available, the system may use NTLM instead. The response says so.

Bruno has no such type. IamApi writes it in a form that Bruno keeps:

<<< @/examples/auth/negotiate.yml

## Your session is asked for, never given silently

A malicious server could use your session to pass for you. Before presenting it to a server for the first time, IamApi asks. The agreement covers this server only, and `http` and `https` separately. It is remembered for this collection on this computer, and there is [no screen yet to withdraw it](/help/limits#secrets).

## Body and connection

Until the server has accepted you, IamApi announces the body without sending it, and most servers then receive it once. Some ask for it at once and receive it twice; the request itself runs only once.

NTLM needs the whole exchange on one connection. A device in between that cuts it makes the authentication fail.
