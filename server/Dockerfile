# openComposer server: the backend, the MCP server and the browser UI (OC_UI_PORT), no window.
# Build from the repository root:  docker build -f server/Dockerfile -t opencomposer-server .
FROM node:22-bookworm-slim AS ui
WORKDIR /src/ui
COPY ui/package.json ui/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY ui ./
# The UI's browser fixture shows the release notes, so the build reads them.
COPY CHANGELOG.md /src/CHANGELOG.md
RUN npm run build

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY app app
# The changelog is read at build time by the desktop updater only, but keep paths valid.
COPY CHANGELOG.md ./
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p opencomposer-server \
 && cp target/release/opencomposer-server /opencomposer-server

FROM debian:bookworm-slim
# innoextract unpacks Control4's management set (proxy commands and events) on demand.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates innoextract tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin opencomposer \
 && mkdir -p /data && chown opencomposer /data
COPY --from=build /opencomposer-server /usr/local/bin/opencomposer-server
COPY --from=ui /src/ui/dist /usr/share/opencomposer/ui
USER opencomposer
# OC_UI_DIR only says where the page is: the UI is served once OC_UI_PORT is set.
ENV OPENCOMPOSER_DATA=/data OC_LISTEN=all OC_MCP_PORT=7710 OC_UI_DIR=/usr/share/opencomposer/ui
VOLUME /data
EXPOSE 7710
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD ["opencomposer-server", "health"]
ENTRYPOINT ["tini", "--", "opencomposer-server"]
CMD ["serve"]
