---
description: Send the same request to your computer, staging and production with environments, and protect the ones that hold real data.
---
# Environments

An environment is a set of variables for one server: local, staging, production. Requests use `{{baseUrl}}`, and you change target without touching them.

1. Press <kbd>Ctrl</kbd> <kbd>E</kbd> and choose **New environment**.
2. Name it and add its variables, for example `baseUrl`.
3. Press <kbd>Ctrl</kbd> <kbd>E</kbd> again to switch from one to another.

The name of the active environment is always next to the send button. The color of the interface follows it. It comes from the name, or from the color you choose, which is written in the file and shared with your team.

![The variables of an environment, one of them secret, its color and its protection](/images/environment-en.webp)

## Protect real data

Tick **Ask before writing** in the settings of an environment. Every request other than GET, HEAD and OPTIONS then asks for confirmation, with the exact address. The request for an OAuth 2.0 token and the writes sent by scripts ask too.

![The confirmation shown before a POST in production](/images/production-en.webp)

This choice stays on your computer. Your colleagues make their own.

## The file

Each environment is a file in the `environments` folder of the collection. Its name is the name of the file.

<<< @/examples/shop/environments/Local.yml

`apiKey` is secret: only its name is in the file, and its value is in [the vault](/vault/vault).

## Inherit from another environment

An environment can take the variables of another one and change only some of them. Open it with **Edit**, and choose **Add a parent** under **Inherits from**. In the file, this is `extends`:

<<< @/examples/shop/environments/Staging.yml

Here, `currency` and `apiKey` come from `Local`. An inherited secret is the one of the parent: `apiKey` has here the value entered for `Local`. Declare it in `Staging` too to give it its own. There can be several parents: the last one wins over the others. The arrow moves one up.

If the parent does not exist, or if two environments extend each other, IamApi says so and sends nothing.

## No environment

You can also work with **No environment**. Only the variables of the collection, folders and requests are then used, along with the global ones.
