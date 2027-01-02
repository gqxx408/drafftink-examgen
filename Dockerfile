# drafftink-sharing 服务端容器：Rust axum + PostgreSQL 客户端。
# 多阶段构建，仅编译 item-api（gateway 变体是 lib 函数，由 drafftink-gateway 复用）。
#
# 构建前需把 path 依赖放到构建上下文：
#   .ci-contracts/ -> /drafftink-contracts（Cargo.toml 的 "../drafftink-contracts"）
#   .ci-id/        -> /drafftink-id（item-api 依赖 "../drafftink-id/client"）
# 见 scripts/build-image.sh 与 release.yml 的 container job。

ARG RUST_IMAGE=rust:1.99-slim-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

FROM ${RUST_IMAGE} AS builder
ENV CARGO_NET_RETRY=10 \
    CARGO_HTTP_MULTIPLEXING=false \
    CARGO_INCREMENTAL=0
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY .ci-contracts /drafftink-contracts
COPY .ci-id /drafftink-id

RUN cargo build --release -p item-api --locked

FROM ${RUNTIME_IMAGE}
RUN groupadd --system sharing \
    && useradd --system --gid sharing sharing

COPY --from=builder /app/target/release/item-api /usr/local/bin/item-api

USER sharing
# 容器内需监听所有网卡；L3 密钥等其他变量由运行时注入（缺失即拒绝启动）。
ENV SHARING_BIND=0.0.0.0:8081 \
    RUST_LOG=info
EXPOSE 8081

ENTRYPOINT ["/usr/local/bin/item-api"]
