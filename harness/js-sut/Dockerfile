# JS system under test: the pinned reference app on Node 20 plus the harness
# preload. Build with `cargo xtask js-image` (context: repository root).
FROM node:20-bookworm-slim@sha256:2cf067cfed83d5ea958367df9f966191a942351a2df77d6f0193e162b5febfc0

# Optional build secrets, forwarded by `cargo xtask js-image` when present on the
# host: npmrc (registry mirror and its credentials) and node_extra_ca_certs (CA
# bundle for a TLS-intercepting proxy). They never end up in an image layer, and
# npm ci verifies every tarball against the lockfile integrity hashes either way.

WORKDIR /harness
COPY harness/js-sut/package.json harness/js-sut/package-lock.json ./
RUN --mount=type=secret,id=npmrc,target=/root/.npmrc,required=false \
    --mount=type=secret,id=node_extra_ca_certs,required=false \
    if [ -f /run/secrets/node_extra_ca_certs ]; then export NODE_EXTRA_CA_CERTS=/run/secrets/node_extra_ca_certs; fi; \
    npm ci --no-audit --no-fund

WORKDIR /app
COPY reference/mergeable/package.json reference/mergeable/package-lock.json ./
RUN --mount=type=secret,id=npmrc,target=/root/.npmrc,required=false \
    --mount=type=secret,id=node_extra_ca_certs,required=false \
    if [ -f /run/secrets/node_extra_ca_certs ]; then export NODE_EXTRA_CA_CERTS=/run/secrets/node_extra_ca_certs; fi; \
    npm ci --no-audit --no-fund --omit=dev
COPY reference/mergeable/ ./
COPY harness/js-sut/preload.cjs harness/js-sut/run.cjs /harness/

EXPOSE 3000
CMD ["node", "--require", "/harness/preload.cjs", "/harness/run.cjs"]
