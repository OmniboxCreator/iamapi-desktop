---
description: Paste a curl command from a terminal, a browser or a documentation, and know what is taken from it.
---
# Paste a curl command

Copy the command and paste it in the address field, or on the home screen. IamApi opens a new request with the same method, headers, body and authentication. The request you were editing is not touched.

<<< @/examples/curl.sh

Commands copied from a browser work too, whether for bash, for `cmd` or for PowerShell. Nothing in the command is run: no file is read, no variable or `$(…)` is replaced.

On the home screen, <kbd>Enter</kbd> also sends the request, but only if everything was taken. Pasted in an address field, it is never sent by itself.

## Passwords and tokens

A password given with `-u` and a token in an `Authorization` header go to [the vault](/vault/vault). The request keeps only the name of a secret variable, so the file can be shared.

## What is taken

| Option | Result |
|---|---|
| `-X`, `-I`, `-G` | Method, or data moved to the address |
| `-H`, `-A`, `-e`, `-b name=value` | Headers |
| `-d`, `--data-raw`, `--data-binary`, `--data-urlencode`, `--json` | Body |
| `-F`, `--form-string` | Multipart form, files included |
| `-T` | File sent as the body |
| `-u` with `--basic`, `--digest`, `--ntlm` or `--negotiate` | Authentication |
| `--oauth2-bearer`, `--aws-sigv4` | Authentication |
| `--url-query` | Parameters |
| `-L`, `--max-redirs`, `-m` | Redirects and time limit |
| `-k` | Certificate not checked, for this server and on this computer only |

As in curl, redirects are not followed unless the command has `-L`.

## What is not

The banner **Left out of the curl command:** names each option without an equivalent. The most common are:

- `-x` (proxy): a request does not carry its own. Write it in [the settings or in the collection](/network/proxy).
- `--cert`, `--key`, `--cacert`: add them in [the certificates](/network/certificates).
- `--http1.1`, `--http3` and similar: the version is agreed with the server. `--http2` is accepted without a remark.
- `-b file`, `-K file` and `-H @file`: files are not read.
- Several addresses, `--next`, or a second command: only the first request is taken.
- Braces and brackets that curl expands into several addresses: kept as text.

There is no export to curl in this version.
