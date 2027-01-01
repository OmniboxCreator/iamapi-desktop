---
description: Short answers about price, accounts, privacy, teams, Bruno and Postman.
---
# Frequent questions

## Is IamApi free, even at work?

Yes. The code is under the MIT license, and every feature is free for personal and commercial use. Donations are optional.

## Do I need an account or an internet connection?

No account. IamApi works offline: only the requests you send need a network. See [what goes over the network](/help/data#what-goes-over-the-network).

## How do I share requests with my team?

Put the collection folder in Git. See [Work with Git](/collections/git).

## Can my colleagues see my passwords?

No. The files hold only the names of secret variables. Each person enters their own values. See [The vault](/vault/vault).

## Why does IamApi ask so many questions?

Each question protects a secret: a new server, a script, a file outside the collection. Most are asked once and remembered. If one surprises you, refuse and look at what changed in the collection.

## Can I use IamApi and Bruno on the same folder?

Yes, with collections in YAML. Each tool keeps what it does not know. See [Coming from Bruno](/start/from-bruno).

## Can I run a whole collection, or run tests in CI?

Yes. In the application, [choose **Run…**](/collections/run) in the menu of a folder or a collection. [In CI](/help/continuous-integration), the `iamapi-cli` command plays the same requests and writes a JUnit report.

## Can I change the language or the theme?

Yes, in **Settings → Appearance**: English or French, dark, light, or the same as the system.

## Can I open several requests at once?

Yes. A single click in the tree reuses the same tab; a double click, or a change in the request, keeps it open. You can turn this off in **Settings → Appearance**.

## Is it safe to use with production?

This is a preview: start with test data. Then mark the production environment with [**Ask before writing**](/variables/environments#protect-real-data).
