---
title: Run a folder or a whole API collection
description: Run all the requests of a folder or a collection, in order, with data, tests and delays, read the results and save a report.
---
# Run a folder or a collection

Right-click a folder or the collection in the tree and choose **Run…**. Its **Run** panel opens beside the results. Press <kbd>Ctrl</kbd> <kbd>Enter</kbd> to start, <kbd>Escape</kbd> to stop.

![The requests to run on the left, the results with one failure on the right](/images/run-en.webp)

To run the same thing from a terminal or a server, use [the command](/help/command-line).

## Choose what runs, and in which order

Requests run in the order of the tree, subfolders included.

- Untick a request to leave it out. The box above the list ticks or unticks them all.
- Drag a request, or press <kbd>Alt</kbd> with an arrow, to move it. This changes the order here only. **Restore the tree order** undoes it.
- Pages and scripts that are not requests cannot be sent. A line under the list names them.

Unsaved changes are used too: what you see is what runs.

## Options

A closed **Options** line sums up what you changed.

| Option | Effect |
|---|---|
| **Iterations** | Runs everything several times, 10,000 at most |
| **Data file** | Runs everything once per row, see below |
| **With one of these tags**, **Without these tags** | Keeps or leaves out requests by tag. Leaving out wins |
| **Only requests that have tests** | Leaves out the others |
| **Scripts and tests** | The [agreement](/scripts/running#allow-the-scripts-of-a-collection) of this collection. Without it, requests are sent but nothing is tested, and a banner says so |
| **Stop at the first failure** | The requests left are counted as not run |
| **Count a status of 400 or more as a failure** | Otherwise, an error response without a test only raises a warning |
| **Delay between two requests** | In milliseconds, even from one iteration to the next |
| **Parallel iterations** | Up to 20 at the same time |

Tags are set in the **Settings** panel of a request or a folder. Those of a folder apply to everything inside.

## Repeat with a data file

Choose a `.csv` file, or a `.json` file that holds a list of objects. Each row makes one iteration, and each column a variable:

<<< @/examples/series/customers.csv

Here, `{{id}}` is `42`, then the next value. A script reads the whole row with `bru.runner.iterationData`:

<<< @/examples/series/look-up.yml

The first rows are shown before you start:

![The options of a run, with a data file and its first rows](/images/run-data-en.webp)

A column with a name such as `password`, or that fills a secret variable, stays hidden there, in the results and in the reports.

- The separator is a comma, a semicolon or a tab. The text must be in UTF-8.
- Values of a CSV file are texts. Those of a JSON file keep their type.
- A row that is too short, or a column without a name, is refused before anything is sent, with its line number.
- 16 MiB and 10,000 rows at most. The file is read when you choose it: choose it again after a change.

## Cookies and variables

A run starts afresh, without the cookies and script variables of the requests you sent by hand, and leaves none behind. So what passes here also passes with the command. Only OAuth 2.0 tokens you already have are used again.

Inside a run, cookies and variables go from one request to the next, and from one iteration to the next. With parallel iterations, each one starts without any.

A script can change what comes next: `bru.runner.setNextRequest('Customers/Create a customer')` jumps to a request by its path or its name, `setNextRequest(null)` ends the iteration, `bru.runner.skipRequest()` skips the request and `bru.runner.stopExecution()` ends the run. Asking for a request that is not in the run is a failure.

## Questions during a run

The questions are those of a single send: a [new server](/vault/servers) for a secret or for a script, a key of `.env`. Each one is asked once for the whole run. If you refuse, the run stops and nothing else leaves. A [proxy set by the collection](/network/proxy#the-proxy-of-a-collection) stops it too, until you accept it by sending one of the requests alone.

In a [protected environment](/variables/environments#protect-real-data), one question at the start lists the requests that write. If a script or a changed file then sends one of them elsewhere, or adds another write, IamApi asks again, once for each server.

A `{{?name}}` variable is asked once.

## Read the results

Each finished request has its line, and a failure says why on its own. **Failures** shows only these. “Unchecked” shows responses with a status of 400 or more that no test checks: they do not fail the run, but you should know.

Click a line to read its response, headers, timeline and tests. **Back to the list** returns to the same place. **Run again** uses what the panel shows now.

The run passes if at least one request passed and none failed. A run where nothing ran is not a success.

Responses are kept until the next run or until the tab closes, 256 MiB in all. Beyond that, a line keeps its status and its tests, but not its response.

## Save a report

**Report…** saves the results:

- **HTML**: a page to open in a browser, without any network.
- **JUnit**: the format that continuous integration tools read.
- **JSON**: for your own programs.

A report holds addresses, statuses, durations, tests and errors, with known secrets masked. **Include headers and bodies, with known secrets masked** adds the rest, cut beyond 64 KiB.

::: warning Before you share a detailed report
A response can hold a value that nothing declares secret, such as a token the server has just made. Read the report first.
:::

## What does not run

- GraphQL, gRPC and WebSocket requests fail with their reason. IamApi [does not send them yet](/help/limits).
- There is no schedule. Use the command in a [continuous integration tool](/help/continuous-integration).
- If you close the tab, the run stops and its results are gone. Save the report first.
