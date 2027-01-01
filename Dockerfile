# The iamapi-cli command. No image is published, build yours:
#   docker build --tag iamapi-cli - < Dockerfile
#   docker run --rm --user "$(id -u):$(id -g)" --volume "$PWD:/work" iamapi-cli run . --env Staging --scripts
FROM --platform=linux/amd64 debian:13-slim AS download
ARG VERSION="0.5.0"
# Address that holds v<version>/<file>, for a mirror.
ARG BASE_URL="https://github.com/OmniboxCreator/iamapi-desktop/releases/download"
WORKDIR /download
ADD $BASE_URL/v$VERSION/iamapi-cli-$VERSION-linux-x64.tar.gz $BASE_URL/v$VERSION/SHA256SUMS.txt ./
RUN sha256sum --check --ignore-missing SHA256SUMS.txt && tar -xzf iamapi-cli-$VERSION-linux-x64.tar.gz

FROM --platform=linux/amd64 debian:13-slim
RUN apt-get update && apt-get install --yes --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=download /download/LICENSE /usr/share/doc/iamapi-cli/copyright
COPY --from=download /download/iamapi-cli /usr/local/bin/
USER 1000:1000
WORKDIR /work
ENTRYPOINT ["iamapi-cli"]
