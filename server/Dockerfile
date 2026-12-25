# openComposer server: the backend and MCP server, no window or web frontend.
# Build from the repository root:  docker build -f server/Dockerfile -t opencomposer-server .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY app app
# The changelog is read at build time by the desktop updater only, but keep paths valid.
COPY CHANGELOG.md ./
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p opencomposer --no-default-features --bin opencomposer-server \
 && cp target/release/opencomposer-server /opencomposer-server

FROM debian:bookworm-slim
# innoextract unpacks Control4's management set (proxy commands and events) on demand.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates innoextract tini \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin opencomposer \
 && mkdir -p /data && chown opencomposer /data
COPY --from=build /opencomposer-server /usr/local/bin/opencomposer-server
USER opencomposer
ENV OPENCOMPOSER_DATA=/data OC_LISTEN=all OC_MCP_PORT=7710
VOLUME /data
EXPOSE 7710
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD ["opencomposer-server", "health"]
ENTRYPOINT ["tini", "--", "opencomposer-server"]
CMD ["serve"]
