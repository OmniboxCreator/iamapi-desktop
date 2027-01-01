---
description: Use variables in addresses, headers and bodies, know which value wins, and generate or ask for values.
---
# Variables

Write a name between double braces, and IamApi replaces it when sending: `{{baseUrl}}/customers`. It works in the address, the headers, the body, the authentication and file paths. No spaces inside the braces.

Declare variables in the **Variables** panel (**Vars** when the pane is narrow) of a request, a folder, the collection or an environment. The panel also lists every variable visible from there, with its origin.

To create one quickly, select some text in a field and press <kbd>F2</kbd>. On an existing variable, <kbd>F2</kbd> changes its value.

## Which value wins

When a name exists at several levels, the closest one to the request wins:

1. a value set by `bru.setVar` in a [script](/scripts/running), or typed in a question;
2. the request;
3. its folder, then the folder above;
4. the active environment, then those it [inherits from](/variables/environments#inherit-from-another-environment);
5. the collection;
6. the global variables.

A value that a script sets at another level, with `bru.setEnvVar` or `bru.setCollectionVar` for example, takes the place of the value of the file at that level, no higher.

A secret variable without a value hides the weaker levels: IamApi stops instead of sending another value.

## A variable without a value

Nothing is sent. IamApi names the missing variable and offers to give it a value, to switch to an environment that has one, or to send anyway with the braces left as they are.

## Types and objects

A variable is a text. To change that, choose the **Type** column of its row: number, boolean, object or null. In a script, `bru.getEnvVar` then gives a number or an object instead of a text.

With the type **object**, a variable holds a JSON object. Read a part of it with a path: `{{customer.address.city}}` or `{{items[0].id}}`.

A variable can use others: with `host` set to `api.shop.example`, `baseUrl` can be `https://{{host}}/v2`. Values from a secret or a script are never read again for variables: they are sent as they are.

## Generated values

These names produce a new value each time they are used:

<!-- names: generated -->

| Name | Value |
|---|---|
| `{{$guid}}`, `{{$randomUUID}}` | A random UUID |
| `{{$timestamp}}` | Seconds since 1970 |
| `{{$isoTimestamp}}` | Current time in UTC, such as `2027-01-03T10:12:00.000Z` |
| `{{$randomInt}}` | A whole number from 0 to 1000 |
| `{{$randomBoolean}}` | `true` or `false` |
| `{{$randomFirstName}}`, `{{$randomLastName}}`, `{{$randomFullName}}` | A name, from a short list |
| `{{$randomUserName}}` | A user name |
| `{{$randomEmail}}`, `{{$randomExampleEmail}}` | An address at `example.org` |
| `{{$randomHexColor}}` | A color such as `#5b9bff` |

Within one field, the same name gives the same value. Other generated names of Postman are kept as text and count as missing.

## Ask at each send

`{{?name}}` opens a small question before sending. It suits a one-time code or a customer number. Do not use it for a secret: the value can be read by scripts and is not masked.

## Global variables

**Settings → Sending → Global variables (JSON)** holds values for every collection on this computer, as a JSON object. They are stored in plain text: no secret there.
