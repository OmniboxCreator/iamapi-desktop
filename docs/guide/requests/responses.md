---
description: Read, search, copy and save a response, understand its timeline, and find previous responses.
---
# Responses

The status, the time and the size are at the top. Below, **Body**, **Headers**, **Timeline** and, if the request has scripts or tests, **Results**.

## Body

JSON and XML are formatted. Choose **Raw text** to see exactly what was received. You can fold a block, search (<kbd>Ctrl</kbd> <kbd>F</kbd>), copy, or **Save to a file**.

- The search ignores case and takes accents into account.
- A body over 10 MB is not shown by itself: choose **Show**, or save it.
- PNG, JPEG, GIF and WebP images are displayed, up to 10 MB and 16 million pixels.
- **Preview** opens an HTML page or an SVG image in a separate window, without scripts or network. Up to 1 MB.

Secrets are replaced by `•••` in what is shown and copied, even when the server sends them back in another form, such as Base64. Under **Headers**, **Show hidden values** reveals them. The file made by **Save to a file** holds the body as received.

## Timeline

![The time spent on each step, the server, the protocol and the certificate](/images/timeline-en.webp)

The **Timeline** shows how long each step took: name lookup, connection, proxy, TLS, sending, waiting and download. Below you find the address contacted, the proxy and what chose it, the version of HTTP and TLS, the redirects followed, and the request as it was sent, with its headers.

A long **Waiting for the server** means that the server is slow, not your network.

## Several responses

Each tab keeps its last response. **Recent sends**, under the tree, shows the latest ones of this session. Click one to bring it back.

IamApi keeps the last 20 responses, and those of the open tabs. They are erased when the application closes: save the ones you need. The cross to the right of the status (**Clear the response**) clears one at once, from the disk and from the list.

## When there is no response

The panel says at which step it stopped, whether something was sent, and what to do. If the request may have reached the server, IamApi says so: check before you send a POST again.

[The most common errors](/help/troubleshooting)
