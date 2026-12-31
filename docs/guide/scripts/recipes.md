---
description: Ready-made scripts - get a token, chain requests, sign, wait for a job, share code, store a secret and show a table.
---
# Script recipes

Each script below is run against a local server at every version of IamApi. Copy one, then change the addresses and names. They use a variable `baseUrl` of the active environment.

To run them, first [allow the scripts of the collection](/scripts/running).

## Test a response

In the **Scripts** panel, choose **Tests** in the menu at the top, or **After response**:

<<< @/examples/scripts/tests-basic.js

Check a whole structure with a JSON schema:

<<< @/examples/scripts/tests-schema.js

## Get a token before the request

Before the request, on the collection or a folder to serve all requests below:

<<< @/examples/scripts/before-token.js

To ask only when the previous one has expired:

<<< @/examples/scripts/before-token-kept.js

If your server speaks OAuth 2.0, [the form](/auth/oauth2) does this without a script.

## Use a value of one request in the next

After the response of the first one:

<<< @/examples/scripts/after-id.js

Then write `{{customerId}}` in the address of the second one. The value stays until IamApi closes.

To play the first request from the second one:

<<< @/examples/scripts/before-run-request.js

A script of the collection also runs in the request it calls. Check `req.getName()` first if this would go round in circles.

## Change the body before sending

<<< @/examples/scripts/before-body.js

## Sign the request

<<< @/examples/scripts/before-sign.js

## Do not send

<<< @/examples/scripts/before-skip.js

## Wait for a job to end

After the response that started the job:

<<< @/examples/scripts/after-wait.js

A script stops after 30 seconds.

## Share code between requests

Put a file in the collection, for example `lib/money.js`:

<<< @/examples/shop/lib/money.js

Then load it. The path starts at the root of the collection:

<<< @/examples/scripts/before-module.js

This needs the second agreement, **Also allow reading JS, CJS and JSON files in this collection, including node_modules**.

## Set a cookie

<<< @/examples/scripts/before-cookie.js

## Keep a renewed secret

`refreshToken` must already be declared as a secret variable. IamApi asks before replacing its value:

<<< @/examples/scripts/after-secret.js

## Show a table or a page

A table goes to **Results**:

<<< @/examples/scripts/after-table.js

A page is a Handlebars template. **Open the page** shows it in its own window:

<<< @/examples/scripts/after-page.js

The page cannot reach the network by itself. IamApi fetches the scripts, style sheets and images it asks for, such as a chart library, after asking you for each server. Such a server can receive what the page shows, and is then accepted for every script of the collection.

## Write in the log

<<< @/examples/scripts/before-log.js

The lines appear in the **Script console** of **Results**. Secrets are masked there.
