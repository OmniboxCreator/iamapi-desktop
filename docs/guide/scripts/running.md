---
description: Allow scripts for a collection, know when each one runs, accept their servers and read what they did.
---
# Run scripts

A script is JavaScript that runs before a request is sent or after its response. Write it in the **Scripts** panel of a request, a folder or the collection. It runs only once you allow it.

![A script asks for a token, and the results show the tests and the log](/images/scripts-en.webp)

## Allow the scripts of a collection

Tick **Run the scripts and tests of “…” until the application closes**. Do it only if you know who wrote the collection: its scripts can read its secrets, change its requests and send others.

- The agreement ends when IamApi closes. Untick the box to end it sooner: what the scripts wrote is then forgotten.
- Without it, the request is sent and its scripts and tests are skipped. The address line says so.
- If a script changed outside the application, after a `git pull` for example, IamApi asks again.
- The request must be saved in a collection.

A second box, **Also allow reading JS, CJS and JSON files in this collection, including node_modules**, is needed for `require('./file.js')`.

## Accept each server

The first time a script contacts a server, IamApi shows the address and asks. The same question comes for the request itself when a script prepared it after reading a secret, the response to a request it sent, or what your computer or your network answers. If you refuse once, the whole send stops.

These agreements are kept with the collection, on your computer. [Review or remove them](/vault/servers#review-and-remove).

In a [protected environment](/variables/environments#protect-real-data), each write sent by a script also asks for confirmation.

In any environment, a script that changes a secret of the vault asks first, once for each secret until the application closes.

## When each script runs

1. **Before request**: collection, then folders, then the request.
2. The request is sent.
3. **After response**: the request, then folders, then the collection. At each of these levels, the [values to keep](/scripts/assertions#keep-a-value-without-code) come right after the scripts.
4. The [checks without code](/scripts/assertions).
5. The tests: the request, then folders, then the collection.

Each script starts with a clean engine: a `const` of one is unknown to the next. To pass a value, use `bru.setVar`.

A collection can keep the order collection, folders, request everywhere: in its **Scripts** panel, set **After scripts and tests** to **From the collection to the request**. Bruno reads the same setting, in `opencollection.yml`:

<<< @/examples/sequential.yml

## Play several requests

To play a folder or a whole collection with its tests, see [Run a folder or a collection](/collections/run).

## What stays from one send to the next

Values set with `bru.setVar`, `bru.setEnvVar` and similar stay in memory until IamApi closes, separately for each environment. They are never written to the files of the collection, and are listed with the other variables.

## Read the results

**Results** shows each test, passed or failed, then the **Script console** with `console.log`. An error says whether the script is the one of the collection, of a folder or of the request, then gives the file and the line of each call, and the text around the faulty line.

A script that fails before the request, or a failing `test()` there, stops the send. A failure after the response only marks the result.

## Limits

- 30 seconds per script. The time you take to answer a question does not count.
- 16 MiB for a body given to a script, 256 MiB of memory.
- 1,000 results and log lines, or 1 MiB, per send.
- 1 MiB or 1,024 values kept between sends.
- 10 requests calling one another with `bru.runRequest`, and 100 in all.

Scripts run in a separate process, without access to your disk, to other programs or to the window. There is no `window`, no `process`, no `fs`.
