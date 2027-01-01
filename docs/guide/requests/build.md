---
description: Write the address, parameters and headers of a request, and set its time limit, redirects and encoding.
---
# Address, parameters and headers

Choose the method, type the address, press <kbd>Ctrl</kbd> <kbd>Enter</kbd>. The line under the address shows the real one, with variables replaced: it is what will be sent.

An address without `http://` or `https://` is sent over `http://`. Type `https://` when the server expects it.

The menu offers GET, POST, PUT, PATCH, DELETE, HEAD and OPTIONS. For another method, save the request, then use **Open the text** from the search (<kbd>Ctrl</kbd> <kbd>K</kbd>) and change `method` in the file.

## Parameters

The **Parameters** panel (**Params** when the pane is narrow) and the end of the address are the same thing. Add a row and `?page=1` appears; change the address and the table follows. Untick a row to leave a parameter out without losing it.

For a path parameter, write its name after a colon: `/customers/:id`. A row appears for `id`.

<<< @/examples/shop/Customers/Read a customer.yml

## Headers

A header can be written on the collection, on a folder or on the request. The closest one wins when names are equal. A row that is not ticked does not hide the one above it.

Paste several lines at once, `Name: value` or two columns of a spreadsheet, and each becomes a row. This works in every table.

IamApi adds these headers when you do not write them:

| Header | Value |
|---|---|
| `Host` | The server of the address. Always sent |
| `User-Agent` | `IamApi/` and the version |
| `Accept` | `application/json, text/plain, */*` |
| `Accept-Encoding` | `gzip, deflate, br, zstd` |
| `Content-Type` | The type of the body, if there is one |
| `Content-Length` | The size of the body |

To remove one, untick it under **Automatic headers** in the **Settings** panel of the request, of its folder or of the collection. This list is not in the settings of the application (<kbd>Ctrl</kbd> <kbd>,</kbd>). [Authentication](/auth/overview) replaces an `Authorization` header written by hand.

## Settings of a request

| Setting | If you change nothing |
|---|---|
| **Time limit** | 30,000 ms. `0` for no limit |
| **Follow redirects** | **Yes** |
| **Redirects at most** | 5 |
| **Encode the address** | **Yes**. Spaces and accents become `%20`, `%C3%A9`. What is already encoded stays |
| **Keep authentication** | **No**. After a redirect to another server, your credentials are not passed on |
| **Server certificate** | **Checked**. See [Certificates](/network/certificates) |

A request takes the settings of its folder, then of its collection, then those of the application. Change them where they are useful to most requests.

With **Encode the address** set to **No**, the address is sent as it is. A space then stops the request, because it would break it.

## What it does not do

- Only HTTP requests can be sent. GraphQL, gRPC and WebSocket files are kept, not sent. A GraphQL query can still be sent as a JSON body with `query` and `variables`.
- HTTP/2 and HTTP/1.1 are agreed with the server. You cannot force one of them, and HTTP/3 is not supported.
