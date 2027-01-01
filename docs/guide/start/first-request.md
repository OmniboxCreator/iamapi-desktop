---
description: Send a request in IamApi, read the answer, save it in a collection and check its status.
---
# Send a first request

Type an address in the field of the home screen and press <kbd>Enter</kbd>. No account, nothing to configure.

You can also paste a `curl` command there, from a documentation or from the network tab of a browser. If everything in it is supported, IamApi opens it and sends it. Otherwise it opens the request, tells you what was left out, and sends nothing. See [Paste a curl command](/requests/curl).

![The request on the left, the response on the right, and the collection tree beside them](/images/request-en.webp)

## Try with ready-made examples

On an empty home screen, choose **Explore IamApi**, then **Preview examples** and **Import**. You get a small collection with two GET requests and one POST. The import works offline. Sending contacts `jsonplaceholder.typicode.com`, a public service: use fictional data only.

## Save the request

A request lives in a *collection*, which is an ordinary folder on your disk.

1. Press <kbd>Ctrl</kbd> <kbd>S</kbd> and give the request a name.
2. Choose **Create a collection**. Give it a name and a place, for example in the repository of your API. If a collection is already open, choose it instead, or one of its folders.
3. Choose **Save**.

**Create a collection** is also on the home screen and in the search (<kbd>Ctrl</kbd> <kbd>K</kbd>).

IamApi writes one readable YAML file per request. Until you save, your changes are kept as a draft: closing the application does not lose them.

## Check the status by itself

1. Open the **Tests** panel of the request and choose **Add assertion**.
2. Keep `res.status`, `eq` and `200`.
3. Tick **Run the scripts and tests of “…” until the application closes** and answer **Allow**. Tests and scripts never run without this agreement.
4. Send again and open **Results** in the response.

You can check much more than the status: see [Checks without code](/scripts/assertions).

## Next

- [Use the same request on several servers](/variables/environments) with environments.
- [Keep a token out of your files](/vault/vault) with the vault.
- [Share the collection through Git](/collections/git).
