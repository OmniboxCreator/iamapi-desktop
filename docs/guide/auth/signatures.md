---
description: Sign requests for AWS, OAuth 1.0, Akamai EdgeGrid and WSSE.
---
# Signed requests

These methods sign the address, some headers and the body with a key, instead of sending a password. The signature is computed at the very moment of sending, so the preview does not show it.

If the server refuses a signature, first check the clock of your computer.

## AWS v4

<<< @/examples/auth/aws.yml

- **Service** and **Region** are guessed when the address is a standard AWS one, such as `file.eu-west-3.amazonaws.com`. Write them for any other address. Without a region, `us-east-1` is used.
- **Session token** is for temporary keys.
- **Profile of this computer** uses a profile of your `~/.aws` files instead of keys in the request. IamApi asks before signing for a server with it. The agreement is remembered for this collection on this computer, and you can [remove it](/vault/servers#review-and-remove) at any time. Profiles based on a role, SSO or a program are not supported.

## OAuth 1.0

<<< @/examples/auth/oauth1.yml

The signature can be HMAC or RSA with SHA-1, SHA-256 or SHA-512, or `PLAINTEXT`. RSA needs a private key in PEM format, without a password, as a file or as text in the vault. The parameters go in the header, the address or the body; in the body, the request must be a form, otherwise they go in the header.

IamApi signs with a token you already have. It does not run the three-step exchange that gives one.

## Akamai EdgeGrid

<<< @/examples/auth/edgegrid.yml

Fill in **Base URL** only if you must sign for another address than the one of the request. The first 128 KiB of the body are signed; `maxBodySize`, in the file, changes this.

## WSSE

<<< @/examples/auth/wsse.yml

Sends a `UsernameToken` in the `X-WSSE` header, in the same form as Bruno.
