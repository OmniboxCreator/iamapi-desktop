---
title: Ask before a secret goes to a new server
description: Why IamApi asks before a secret goes to a server it is not yet accepted for, and how to review or remove these agreements.
---
# Accepted servers

IamApi asks before a secret goes to a server that is not yet accepted for it. It shows the server and the names of the secrets, and waits for your answer. Refuse, and nothing is sent.

The address comes from the collection, and a `git pull` can change it. Without this question, a changed line would be enough to send your token elsewhere.

## When it does not ask

- The first send of a collection that carries secrets, on this computer: its server is accepted as it is. In a collection you received, read the real address under the address field before this first send.
- A secret that has never been sent, when it goes to a server already accepted for another secret of the collection.
- A server on your own computer, such as `localhost`: nothing leaves it.
- A request that is in no collection: you wrote its address yourself.

## What an agreement covers

- These secrets and this server only: name, port and `http` or `https`. An agreement for `http://` also covers the same server in `https://`, never the reverse.
- Your computer only. Nothing is written in the collection.
- Until you remove it. For a key of [the `.env` file](/variables/dotenv), until the application closes.

A redirect does not carry a secret to another server without its own agreement.

## The OAuth 2.0 token

The browser sometimes gives a token without showing anything, and this token opens what your account opens. So IamApi asks for each server that would receive it, even the first one. An agreement given for a secret does not cover the token. On the command line, this is `--allow-host`.

When the address itself comes from a secret, the agreement for the token lasts until the application closes: writing it on the disk would reveal the address.

## What the question shows

Only the part of the address that comes from your own secrets is masked, and the question says so. If you did not type this secret yourself, after an import for example, reveal it before you accept. Everything the collection, a script or a data file chose can be read, even if it is stored in a variable named like a secret. If a script changed the value of a secret in the vault and the address uses it, IamApi refuses without asking: type this value yourself.

## Scripts have their own list

A script can read every secret of the collection, and whatever answers on your computer or your network. So its servers are accepted for the scripts as a whole, one server at a time: for a request that a script sends itself, and for a request that a script prepared after reading a secret, the response to a request it sent, or what your computer or your network answers. One refusal stops the whole send. See [Run scripts](/scripts/running).

## Review and remove

Right-click the collection in the tree, choose **Edit**, open **Settings**, and choose **Show permissions** under **Allowed servers**. The cross removes an agreement: IamApi will ask again next time.

The same list shows the other agreements given to this collection on this computer:

- **Collection proxy**: the [proxy it chose](/network/proxy), once accepted;
- **Session open on this computer**: each server that receives it, with [NTLM or Kerberos](/auth/digest-ntlm-kerberos);
- **OAuth 2.0 token**: each server that receives it;
- **AWS profile billing**, with the name of yours: each server for which this [profile of this computer](/auth/signatures) signs;
- **Certificate not checked**: each request whose [server certificate](/network/certificates) is not checked. The cross turns the check on again.

## The question surprises you?

Refuse. Then compare the address with the one you expected, and look at the last changes of the collection in Git.
