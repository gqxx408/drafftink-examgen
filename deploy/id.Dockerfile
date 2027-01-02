# drafftink-id 镜像（一键环境用）。
# 构建上下文是 drafftink-examgen 仓库，兄弟仓库通过 additional_contexts 注入：
#   idcontext          -> ../drafftink-id
#   contractscontext   -> ../drafftink-contracts
# 这样不必给兄弟仓库添加 Dockerfile，也不把整个父目录当上下文。

ARG RUST_IMAGE=rust:1.99-slim-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

FROM ${RUST_IMAGE} AS builder
ENV CARGO_NET_RETRY=10 \
    CARGO_HTTP_MULTIPLEXING=false \
    CARGO_INCREMENTAL=0
WORKDIR /src
COPY --from=idcontext . /src/drafftink-id
COPY --from=contractscontext . /src/drafftink-contracts
RUN cargo build --release --locked --manifest-path /src/drafftink-id/Cargo.toml

FROM ${RUNTIME_IMAGE}
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates wget \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system id \
    && useradd --system --gid id id \
    && mkdir -p /data \
    && chown -R id:id /data

COPY --from=builder /src/drafftink-id/target/release/drafftink-id /usr/local/bin/drafftink-id

USER id
WORKDIR /data
ENV ID_BIND=0.0.0.0:8080 \
    ID_DB_PATH=/data/identity.sqlite3 \
    ID_KEY_DIR=/data/keys
EXPOSE 8080
ENTRYPOINT ["drafftink-id"]
