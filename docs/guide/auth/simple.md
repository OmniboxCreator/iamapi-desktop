---
description: Send a bearer token, a username and password, or an API key.
---
# Token, password, API key

These three methods add one value to the request. Nothing else is exchanged with the server.

## Bearer token

Sends `Authorization: Bearer` followed by the token. Use it for a JWT, a personal access token or any token you already have.

<<< @/examples/auth/bearer.yml

If the token comes from a server, let IamApi ask for it: see [OAuth 2.0](/auth/oauth2), or [a script](/scripts/recipes#get-a-token-before-the-request).

## Username and password

HTTP Basic authentication. Sends both, in Base64, with every request. Use it over `https://` only.

<<< @/examples/auth/basic.yml

## API key

Sends one value under the name you choose. **Location** decides where: **Header**, or **Address** for a parameter such as `?api_key=…`. Prefer the header: addresses are often written in the logs of servers.

<<< @/examples/auth/api-key.yml

For two keys in two headers, use the **Headers** panel instead, with secret variables.
