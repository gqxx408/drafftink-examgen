#!/bin/sh
# 从容器 /etc/resolv.conf 读取实际 DNS，写入 nginx resolver 配置。
# Docker 通常提供 127.0.0.11，podman 提供网桥地址（如 10.89.1.1）；
# 动态读取使两种运行时都能用变量 proxy_pass 实现上游动态解析。
set -eu
NS=$(awk '/^nameserver/ { print $2 }' /etc/resolv.conf | tr '\n' ' ' | sed 's/ $//')
if [ -z "$NS" ]; then
  echo "[ERROR] /etc/resolv.conf 无 nameserver" >&2
  exit 1
fi
echo "resolver ${NS} valid=10s ipv6=off;" > /etc/nginx/conf.d/resolver.conf
echo "[INFO] nginx resolver: ${NS}"
exec nginx -g 'daemon off;'
