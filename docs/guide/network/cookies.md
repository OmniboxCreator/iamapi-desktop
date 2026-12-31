---
description: How IamApi receives, sends, shows and forgets cookies.
---
# Cookies

IamApi works like a browser: it keeps the cookies that servers set and sends them back with the next requests. A login request is therefore enough to open a session for the others.

Press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>C</kbd> to see them. You can add, edit or delete a cookie there. Values are hidden until you ask to see them.

## Rules to know

- Each collection has its own cookies. Requests outside a collection share another set.
- They are the same in every environment of the collection. The server of the address decides which ones are sent.
- They stay in memory and go away when IamApi closes.
- `Domain`, `Path`, `Expires`, `Secure` and `SameSite` are respected. `HttpOnly` has no effect here.
- A `Cookie` header written in the request replaces all of them for that request.

## Example

1. Send the request that logs in. The response has a `Set-Cookie` header.
2. Send another request to the same server. Its **Timeline** shows the `Cookie` header.
3. To log out on your side, delete the cookies of the site.

## In a script

`bru.cookies` reads and changes the cookies of the address of the request, and `bru.cookies.jar()` those of any address. See [the reference](/scripts/reference#cookies).

## Limits

A name and its value hold 4,096 bytes at most, and IamApi keeps 180 cookies per site. If a server sets so many that the request becomes too heavy, IamApi says so and offers to delete them.
