---
title: Run API tests in CI with GitHub, GitLab, Jenkins or Azure DevOps
description: Download the iamapi-cli command in a pipeline, check it, run a collection with its tests, and publish a JUnit report.
---
# Continuous integration

[The command](/help/command-line) runs a folder or a whole collection with its tests, writes a JUnit report and fails the job when a test fails. These examples run the collection at the root of the repository. Each one names the version it downloads: change the number to follow a newer one.

In each of them:

- The archive is compared with `SHA256SUMS.txt`, and a difference stops the job.
- There is no vault to open. The secret comes from the secret store of the tool, through `--var`, and `--allow-host` says where it may go.
- `--scripts` runs the scripts and tests. Use it for a collection you trust: whoever changes it can read the secrets you give.
- The report is published even when a test fails.

Linux needs x64 and glibc 2.28 or later: Debian 11, Ubuntu 20.04, Red Hat 8 or newer. Alpine does not work. The command needs the certificates of the system, in the `ca-certificates` package: without them, it sends nothing.

## GitHub Actions

<<< @/examples/ci/github.yml

The action only installs `iamapi-cli`, on Linux x64 and Windows x64. It takes two optional inputs:

| Input | Effect |
|---|---|
| `version` | Another version than the one of the tag, written `X.Y.Z` |
| `base-url` | The address of a mirror, which holds `v<version>/<file>` |

## GitLab

<<< @/examples/ci/gitlab.yml

Failed tests are listed in the merge request and in the **Tests** tab of the pipeline.

## Jenkins

<<< @/examples/ci/Jenkinsfile{groovy}

## Azure DevOps

<<< @/examples/ci/azure-pipelines.yml

## In a container

No image is published. The [`Dockerfile`](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/Dockerfile) of the project builds yours from the archive, after checking it. It needs nothing else from the repository. Replace `X.Y.Z` with the version you want:

```sh
docker build --tag iamapi-cli --build-arg VERSION=X.Y.Z - < Dockerfile
docker run --rm --user "$(id -u):$(id -g)" --volume "$PWD:/work" iamapi-cli \
  run . --env Staging --scripts --reporter-junit report.xml
```

Without `--user`, the program runs as user 1000, who may not be allowed to write the report in your folder. `--build-arg BASE_URL=…` takes the archive from a mirror.

## When the job fails

The [exit code](/help/command-line#exit-codes) says why, and the log names what is missing. The most common reasons:

- Code 6: a secret has no value, or `--allow-host` lacks an address. The message gives the option to add.
- Code 4: the name after `--env` is not the one of a file in `environments`.
- Code 1 although nothing failed: no request ran, because a tag or a folder kept none.
