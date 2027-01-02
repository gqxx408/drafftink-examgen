# Web 控制台镜像：Node 构建静态产物 + nginx 反代（/api/id/* → id，其余 /api/* → item-api）。

ARG NODE_IMAGE=node:22-alpine
ARG NGINX_IMAGE=nginx:1.27-alpine

FROM ${NODE_IMAGE} AS builder
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM ${NGINX_IMAGE}
COPY deploy/nginx.conf /etc/nginx/conf.d/default.conf
COPY deploy/nginx-entrypoint.sh /usr/local/bin/nginx-entrypoint.sh
RUN chmod +x /usr/local/bin/nginx-entrypoint.sh
COPY --from=builder /web/dist /usr/share/nginx/html
EXPOSE 80
ENTRYPOINT ["/usr/local/bin/nginx-entrypoint.sh"]
