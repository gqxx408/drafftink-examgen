# item-api 服务端镜像（一键环境用）。
# 与仓库根 Dockerfile 等价，区别是 path 依赖通过 BuildKit additional_contexts 注入：
#   contractscontext -> ../drafftink-contracts
#   idcontext        -> ../drafftink-id（item-api 依赖 ../drafftink-id/client）
# 无需先跑脚本暂存 .ci-contracts / .ci-id。

ARG RUST_IMAGE=rust:1.99-slim-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

FROM ${RUST_IMAGE} AS builder
ENV CARGO_NET_RETRY=10 \
    CARGO_HTTP_MULTIPLEXING=false \
    CARGO_INCREMENTAL=0
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY --from=contractscontext . /drafftink-contracts
COPY --from=idcontext . /drafftink-id
RUN cargo build --release -p item-api --locked

FROM ${RUNTIME_IMAGE}
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates wget \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system sharing \
    && useradd --system --gid sharing sharing

COPY --from=builder /app/target/release/item-api /usr/local/bin/item-api

USER sharing
WORKDIR /data
ENV SHARING_BIND=0.0.0.0:8081 \
    RUST_LOG=info
EXPOSE 8081
ENTRYPOINT ["/usr/local/bin/item-api"]
