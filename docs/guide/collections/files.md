---
title: API requests as YAML files (OpenCollection)
description: What a collection looks like on disk, how IamApi orders and names files, and what it never touches.
---
# Files of a collection

A collection is a folder with an `opencollection.yml` file. Each request is a YAML file you can read, copy and edit by hand. The format is [OpenCollection](https://www.opencollection.com), the one Bruno uses.

```text
shop/
├── opencollection.yml        name, shared headers, authentication, scripts
├── iamapi.json               identity of the collection, for the vault
├── environments/
│   ├── Local.yml
│   └── Staging.yml
└── Customers/
    ├── folder.yml            what the folder passes on to its requests
    ├── List customers.yml
    └── Create a customer.yml
```

## A request

<<< @/examples/shop/Customers/List customers.yml

`http` is what is sent, `runtime` holds variables, tests and scripts, `settings` the time limit and redirects. `seq` is the position in the tree.

## What a folder passes on

Open a folder or the collection from the tree with **Edit**. Headers, variables, authentication, scripts and settings written there apply to every request below, unless a closer level says otherwise.

<<< @/examples/shop/opencollection.yml

## Create, move, delete

Right-click in the tree, or [use the keyboard](/requests/shortcuts#in-the-collection-tree). You can drag a request to another folder, but not to another collection.

- A name that a system refuses is adapted: `GET /customers?` gives the file `GET -customers-.yml`. The full name stays inside the file.
- An existing file is never replaced: a taken name gets a number.
- **Move to trash** uses the trash of your system, so you can restore the file. A disk without trash, such as a network share, refuses instead of deleting.
- Secrets follow a request or a folder that you rename or move in IamApi.

## Edit the text of a file

Some fields have no form yet. Open the search (<kbd>Ctrl</kbd> <kbd>K</kbd>) and choose **Open the text**, then **Back to the form** when you are done. A file that cannot be read opens as text too, with the faulty line.

IamApi rewrites only what you change. Comments, order and fields it does not know stay.

## What is not shown

- Hidden files and folders, `node_modules` and `target`.
- Folders listed in `extensions.bruno.ignore`, in `opencollection.yml`.
- Files that do not end in `.yml`. `.yaml` is not read, as in Bruno.

If a folder has too many files, IamApi says so and asks you to ignore those you do not need. The limit is 100,000 files and folders.
