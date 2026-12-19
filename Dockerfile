# drafftink-sharing 服务端容器：Rust axum + PostgreSQL 客户端。
# 多阶段构建，仅编译 item-api（gateway 变体是 lib 函数，由 drafftink-gateway 复用）。
#
# 构建前需把契约 path 依赖放到构建上下文的 .ci-contracts/（见 scripts/build-image.sh
# 与 release.yml 的 container job）；Dockerfile 将其 COPY 到 /drafftink-contracts，
# 使 Cargo.toml 里的 path = "../drafftink-contracts" 从 /app 正确解析。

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
