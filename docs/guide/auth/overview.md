---
description: Choose how a request identifies itself, share it from a folder or the collection, and find the page for each method.
---
# Choose an authentication

Open the **Authentication** panel of a request, a folder or the collection, and choose the type. Passwords and tokens go to [the vault](/vault/vault); the file keeps only their name.

Set it once on the collection or a folder. New requests are **Inherited**: they use the closest level above. The panel says which one applies and leads to it.

- **Inherited** on a folder passes on the level above.
- **No authentication** stops the inheritance: nothing is sent. In a file written by hand, no `auth` key means the same; write `auth: inherit` to inherit.
- An authentication replaces an `Authorization` header written by hand.

For example, this `folder.yml` gives a token to every request of the folder:

<<< @/examples/shop/Customers/folder.yml

## Available types

<!-- names: auth -->

| `type` in the file | Name in the application | Page |
|---|---|---|
| `inherit` | **Inherited** | This page |
| `none` | **No authentication** | This page |
| `bearer` | **Bearer token** | [Simple methods](/auth/simple#bearer-token) |
| `basic` | **Username and password** | [Simple methods](/auth/simple#username-and-password) |
| `apikey` | **API key** | [Simple methods](/auth/simple#api-key) |
| `oauth2` | **OAuth 2.0** | [OAuth 2.0](/auth/oauth2) |
| `digest` | **Digest** | [Digest, NTLM and Kerberos](/auth/digest-ntlm-kerberos#digest) |
| `ntlm` | **NTLM** | [Digest, NTLM and Kerberos](/auth/digest-ntlm-kerberos#ntlm) |
| `negotiate` | **Negotiate (Kerberos)** | [Digest, NTLM and Kerberos](/auth/digest-ntlm-kerberos#negotiate-kerberos). Written `ntlm` with the domain `negotiate:` |
| `awsv4` | **AWS v4** | [Signatures](/auth/signatures#aws-v4) |
| `oauth1` | **OAuth 1.0** | [Signatures](/auth/signatures#oauth-1-0) |
| `akamai-edgegrid` | **Akamai EdgeGrid** | [Signatures](/auth/signatures#akamai-edgegrid) |
| `wsse` | **WSSE** | [Signatures](/auth/signatures#wsse) |

Hawk, JWT Bearer and ASAP, which Postman offers, do not exist here. A JWT can be made [in a script](/scripts/libraries#sign-a-jwt).

A type that IamApi does not know stops the request: it is never sent without its authentication.

## After a redirect

Credentials do not follow a redirect to another server. To pass them on anyway, set **Keep authentication** to **Yes** in the settings of the request, and only if you trust both servers.
