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

## Scripts have their own list

A script can read every secret of the collection. So its servers are accepted for the scripts as a whole, one server at a time: for a request that a script sends itself, and for a request that a script prepared after reading a secret. One refusal stops the whole send. See [Run scripts](/scripts/running).

## Review and remove

Right-click the collection in the tree, choose **Edit**, open **Settings**, and choose **Show permissions** under **Allowed servers**. The cross removes an agreement: IamApi will ask again next time.

## The question surprises you?

Refuse. Then compare the address with the one you expected, and look at the last changes of the collection in Git.
