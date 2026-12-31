---
description: Send JSON, XML, text, a form, files or a binary file as the body of a request.
---
# Body and files

Open the **Body** panel and choose the type. IamApi adds the matching `Content-Type`, unless you write your own in the headers.

| Type | `Content-Type` sent |
|---|---|
| **JSON** | `application/json` |
| **XML** | `application/xml` |
| **Text** | `text/plain` |
| **Form** | `application/x-www-form-urlencoded` |
| **Multipart form** | `multipart/form-data`, with its boundary |
| **Binary file** | The type you write, otherwise `application/octet-stream` |

A body goes with any method, GET included.

## JSON and XML

The editor marks the first error and says what is missing. It does not stop you: the text is sent as it is, so you can also test how a server reacts to a wrong body. **Format** lays out the text without changing numbers or `{{variables}}`.

<<< @/examples/shop/Customers/Create a customer.yml

IamApi sends comments too. JSON does not allow them, and most servers refuse them.

## Forms and files

In a **Multipart form**, use the button in the file column to attach one or more files to a field. The type of each file is guessed from its name; you can write another one per field.

A **Binary file** is the whole body. Files are read while they are sent, so their size does not matter.

## Files outside the collection

A collection may come from someone else. It must not be able to send a private file of your computer. So:

- a file inside the collection folder is sent without a question;
- a file elsewhere, or a hidden one (its name or its folder starts with a dot), needs your agreement. Choosing it with the button of the file column gives it. A path typed by hand, or received with the collection, asks when sending: **Allow and send**. The agreement covers this file only, on this computer;
- a file of the data folder of IamApi is always refused.

To see or remove these agreements, right-click the collection in the tree, choose **Edit**, then open **Settings**: **Files allowed outside the folder**.

Write paths relative to the collection, with `/`: `files/photo.png` works on Windows and Linux alike.
