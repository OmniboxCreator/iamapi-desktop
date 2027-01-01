---
title: System proxy, PAC script and proxy sign-in
description: Send requests through the proxy of your system, one you enter or a PAC script, and sign in to it with Basic, Digest, NTLM or Kerberos.
---
# Proxy

IamApi uses the proxy of your system, so there is often nothing to set. To change it, open **Settings → Proxy**.

::: warning Not tested on a real company network
System proxies, PAC scripts, automatic detection and Windows sign-in to a proxy are tested on a Windows test domain, not yet on a real company network. If yours fails, [tell us](https://github.com/OmniboxCreator/iamapi-desktop/issues) with fictional names.
:::

| **Go through** | What it does |
|---|---|
| **The system proxy** | The variables `http_proxy`, `https_proxy`, `all_proxy` and `no_proxy` if they are set. Otherwise, on Windows, the Internet settings, with their script and automatic detection. On Linux, only these variables: the proxy of the desktop settings is not read |
| **No proxy** | Direct connection, even if the system has a proxy |
| **Set by hand** | HTTP, HTTPS, SOCKS4 or SOCKS5, with an account if needed |
| **A script** | A PAC file, by its address or its path |

The **Timeline** of a response says which proxy was used and what chose it.

## Sign in to the proxy

Basic, Digest, NTLM and Negotiate (Kerberos) are supported for HTTP proxies. With NTLM or Negotiate, leave the name and password empty to use the session open on this computer (for NTLM, on Windows only). The password goes to [the vault](/vault/vault).

## Exceptions

With **Set by hand**, list in **Exceptions** the servers to reach without the proxy, separated by commas: `*.internal.example, 10.0.*`. A domain also covers its subdomains, and `:8443` at the end limits the exception to one port.

`localhost` and the other addresses of your computer are always reached directly, unless the proxy is on your computer too. So a proxy that inspects traffic on your own computer can be used, once set by hand.

## A script (PAC)

If the proxy that your script chooses asks for the session open on this computer, IamApi asks you first, once per proxy and per collection. The one from the Windows settings receives it without a question, as in a browser.

An address is read again every 30 minutes, a file at each request. The script never sees the path of an `https` address. If it cannot be reached, the request leaves without a proxy, and the response says so.

## The proxy of a collection

A collection can have its own proxy, the same for the whole team. Right-click the collection in the tree, choose **Edit**, open **Settings**, and set **Proxy** to **Its own**. It comes before the one in the settings of IamApi, and is written in `opencollection.yml`:

<<< @/examples/network/proxy.yml

This proxy sees the servers you contact and, over `http`, everything you send. So nothing leaves before you choose **Accept this proxy**. The agreement covers this host and this port. It is remembered for this collection on this computer, and you can [remove it](/vault/servers#review-and-remove) at any time.

**No proxy** forces a direct connection (`disabled: true` in the file). For Digest, NTLM or Negotiate, write the method before the name: `digest:ada`, `ntlm:DOMAIN\ada`, or `negotiate:` alone for the open session.
