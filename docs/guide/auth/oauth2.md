---
description: Get an OAuth 2.0 token with client credentials, a browser and PKCE, a password or the implicit flow, and know when it is asked for again.
---
# OAuth 2.0

Fill in the form and send the request: IamApi asks for the token first, keeps it, and adds it to each request. **Get a token** does the same without sending the request, which is the best way to check the configuration.

## Which flow

| **Flow** | When |
|---|---|
| **Client credentials** | A program calls another one, without a user |
| **Authorization code** | A person signs in. The browser of your system opens |
| **Password** | An older server that expects the name and password of the user |
| **Implicit** | An old flow. Prefer the authorization code if the server accepts it |

The device flow and requests signed with a client key (`private_key_jwt`) are not supported.

## Client credentials

<<< @/examples/auth/oauth2-client.yml

**Client sent in** chooses between the `Authorization` header and the body of the token request. If the server answers `invalid_client`, try the other one.

## Authorization code

<<< @/examples/auth/oauth2-code.yml

1. Register the **Callback URL** with your provider. It must lead to this computer: `http://127.0.0.1/callback`, or `localhost`, in `http` and not `https`. The address registered for Postman does not work: add this one at your provider.
2. Choose **Get a token**. Your browser opens; give your consent.
3. The browser comes back to IamApi, which exchanges the code for a token.

Without a port in the callback address, IamApi takes a free one each time. If your provider wants the exact address, write a port, such as `http://127.0.0.1:8990/callback`. No online relay is used: the answer never leaves your computer.

PKCE is on with `S256`. The `state` parameter always has a random part, checked on return. IamApi waits five minutes for the browser.

## How long the token lives

- It stays in memory until IamApi closes, and is never written to disk.
- There is one per configuration and per environment: a token for staging never goes to production.
- When it expires, IamApi asks for a new one at the next send. For a flow with a browser, this means a new consent. To use the refresh token instead, add `settings.autoRefreshToken: true` to the file.
- **Delete the token** forces a new request.

## Fields written only in the file

These work, but have no form yet. Open the search (<kbd>Ctrl</kbd> <kbd>K</kbd>) and choose **Open the text**:

| Field | Effect |
|---|---|
| `tokenConfig.source: id_token` | Sends the `id_token` instead of the access token. Add `openid` to the scope |
| `settings.autoRefreshToken: true` | Renews an expired token with the refresh token, when the server gave one |
| `refreshTokenUrl` | Another address to renew the token |
| `additionalParameters.authorizationRequest`, `.accessTokenRequest`, `.refreshTokenRequest` | Lists of `{ name, value, placement }`, for `audience` or `resource` for example. `placement` is `query` for the authorization, and `body`, `query` or `header` for the token; without it, a header |
| `settings.autoFetchToken: false` | Never asks for a token when sending: get it by hand |

## If it fails

The error names the reason given by the server. [Troubleshooting](/help/troubleshooting#oauth-2-0) lists the usual ones.
