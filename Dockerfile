# syntax=docker/dockerfile:1
FROM rust:1.96-bookworm AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY scripts/semantic.py ./scripts/semantic.py
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p zhifu-server -p zhifu && \
    cp target/release/zhifu-server target/release/zhifu /usr/local/bin/

FROM node:24-bookworm-slim AS ui
WORKDIR /src
RUN corepack enable
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN --mount=type=cache,target=/pnpm/store pnpm install --frozen-lockfile --store-dir=/pnpm/store
COPY web/ ./
RUN pnpm run build

FROM debian:bookworm-slim AS release
WORKDIR /srv
COPY LICENSE ./
COPY --from=rust /usr/local/bin/zhifu-server /usr/local/bin/
COPY --from=ui /src/dist ./web/dist
USER 10001:10001
EXPOSE 8080
ENTRYPOINT ["zhifu-server"]
