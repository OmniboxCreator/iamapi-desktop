---
title: Client certificates and company authorities
description: Understand a refused certificate, add the authority of your company, turn the check off for a test server, and present a client certificate.
---
# Certificates

IamApi checks the certificate of every `https` server with the authorities of your system. If the certificate is refused, nothing is sent, and the error says exactly why: expired, wrong name, unknown authority.

TLS 1.2 or 1.3 is required. Older versions are vulnerable and not supported.

## The authority of your company is unknown

First choice: install it in your system, and IamApi uses it.

Otherwise, open **Settings → Certificates** and choose its file under **Added authority (PEM)**. It counts **Besides the system ones**, or **Instead of them**.

If the error names an *intermediate* authority, the server forgot to send part of its chain. Its administrator should fix it.

## A test server with its own certificate

- If the certificate is its own authority, you can add it like the one of a company. IamApi will then also trust any other server it signed.
- Otherwise, set **Server certificate** to **Not checked** in the settings of the request. This is kept on your computer, never in the collection, and only for the server of that address.
- To try once, choose **Send without checking** in the error.

**Settings → Sending → Server certificates** turns the check off for every request. Avoid it: someone on the network could then read your tokens.

## Client certificates

Some servers ask you to present a certificate. Under **Settings → Certificates**, choose **Add a client certificate**, then give the server and the file:

- PEM, with the key in the same file or in another one;
- PFX (PKCS #12).

**Server** accepts a name, `*` and a port: `api.example.com`, `*.internal:8443`. The passphrase goes to [the vault](/vault/vault).

A collection or an environment can have its own, shared by the whole team. Open the collection or the environment with **Edit**, then **Settings**, and choose **Add a client certificate**. They come before those of the IamApi settings, and are written in the file:

<<< @/examples/network/certificates.yml

Keep the key out of Git, or protected by a passphrase. A certificate outside the folder of the collection asks for your agreement once. Choosing it with **Choose…** gives it.

## Limits

- RSA keys of 2048 to 8192 bits, ECDSA P-256, P-384 and P-521, and Ed25519 are supported. The error gives the `openssl` command that converts an old key.
- Certificates in the Windows store or on a smart card cannot be used as client certificates.
- The server must ask for the certificate when the connection opens. Some servers ask only after reading the request; the error then says what their administrator can change.
