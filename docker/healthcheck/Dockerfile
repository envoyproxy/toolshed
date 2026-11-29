# The `healthcheck` binaries and nothing else, to be copied from:
#
#   COPY --from=envoyproxy/toolshed:healthcheck-v<version> /healthcheck /usr/local/bin/healthcheck
#
# `/healthcheck-tls` is the build with TLS support. Both need only glibc
# (2.35 or newer) from the image they are copied into.
#
# The binaries are those of a toolshed bins release, pinned in
# docker-assets.yaml and passed as build arguments.
FROM scratch
ARG TARGETARCH
ARG RELEASE_TAG
ARG VERSION
ARG SHA256
ARG SHA256_TLS
ADD --checksum=sha256:${SHA256} --chmod=0755 \
    https://github.com/envoyproxy/toolshed/releases/download/${RELEASE_TAG}/healthcheck-${VERSION}-${TARGETARCH} \
    /healthcheck
ADD --checksum=sha256:${SHA256_TLS} --chmod=0755 \
    https://github.com/envoyproxy/toolshed/releases/download/${RELEASE_TAG}/healthcheck-tls-${VERSION}-${TARGETARCH} \
    /healthcheck-tls
