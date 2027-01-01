---
title: Test an API response without code
description: Check a response without writing code - expressions, every operator, values, and a complete example.
---
# Checks without code

Open **Tests** and choose **Add assertion**. A row has three parts: what to look at, how to compare it, and the expected value. The result appears in **Results** after each send.

![Three checks in the Tests panel, and the agreement that lets them run](/images/assertions-en.webp)

| Expression | Operator | Expected value |
|---|---|---|
| `res.status` | `eq` | `200` |
| `res.body.items[0].name` | `eq` | `Ada Martin` |
| `res.responseTime` | `lt` | `500` |

Tick **Run the scripts and tests of “…” until the application closes** first: nothing runs without this agreement.

## What you can look at

- `res.status`, `res.statusText`, `res.responseTime`, `res.url`
- `res.headers.content-type`, whatever the case of the name
- `res.body` and any path inside it: `res.body.address.city`, `res.body.items[0].id`, `res.body['first name']`
- `res('items[*].id')`, a [search in the body](/scripts/reference#search-in-the-body)
- `req.method`, `req.url`, `req.headers`, `req.body`

An expression is a path, not code. For a calculation, write a [test](/scripts/recipes#test-a-response).

## Every operator

<!-- names: operators -->

| Operator | Passes when the value |
|---|---|
| `eq`, `equals` | is equal to the expected one. Objects and lists are compared by content |
| `neq`, `notEquals` | is different |
| `gt`, `gte` | is greater than, or greater than or equal to |
| `lt`, `lte` | is less than, or less than or equal to |
| `between` | is between two bounds, included: `200, 299` |
| `in`, `notIn` | is, or is not, in a list: `200, 201` |
| `contains`, `notContains` | contains, or does not contain, a text or an element |
| `startsWith`, `endsWith` | starts or ends with a text |
| `matches`, `notMatches` | matches, or does not match, a regular expression: `^ada@` or `/^ada@/i` |
| `length` | has this length, for a text or a list |
| `isEmpty`, `isNotEmpty` | is an empty, or not empty, text, list or object |
| `isNull` | is `null` |
| `isDefined`, `isUndefined` | exists, or does not |
| `isTruthy`, `isFalsy` | counts as true, or as false: `0`, `''`, `null` and `false` count as false |
| `isJson` | is a JSON object or list |
| `isNumber`, `isString`, `isBoolean`, `isArray` | has this type |

The operators that start with `is` take no expected value. `equals` and `notEquals` come from files made by other tools: the menu writes `eq` and `neq`.

## The expected value

- `200` is a number, `true` a boolean, `null` is null.
- `"200"`, with quotes, is a text.
- `[1, 2]` and `{"a": 1}` are compared by content.
- `{{variables}}` are replaced.
- Spaces around the value are ignored.

If the response holds a text such as `"007"`, the expected value `007` is read as a text too.

## Keep a value without code

A login returns a token that the next request needs? Open **Scripts**, choose **Values to keep** in the menu, then **Keep a value**:

| Expression | Variable | Scope |
|---|---|---|
| `res.body.token` | `token` | **All requests** |
| `res.headers.location` | `createdUrl` | **Environment** |

The next request uses `{{token}}`. The value stays in memory until IamApi closes and is never written to the files. Like checks, this needs your agreement to run the scripts of the collection. A folder or a collection can keep a value for all its requests.

## In the file

<<< @/examples/operators.yml

This request passes entirely against the sample customer used to test this documentation.
