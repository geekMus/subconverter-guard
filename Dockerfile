# 1) Build Vue 3 + Vite frontend
FROM oven/bun:1.3.14-alpine AS web-builder
WORKDIR /app

COPY package.json bun.lock* ./
RUN bun install --frozen-lockfile || bun install

COPY index.html vite.config.ts vite.public.config.ts tsconfig.json tsconfig.web.json ./
COPY src ./src
RUN bun run build:web

# 2) Build Rust single binary with embedded dist/web and dist/public
FROM rust:alpine AS rust-builder
RUN apk add --no-cache musl-dev gcc make pkgconfig

WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./

# 先编译依赖层：使用空壳入口并显式引用全部直接依赖，避免未使用依赖告警。
# 版本相关的 ARG/ENV 必须放在该层之后，否则每次发布都会使依赖层缓存失效。
RUN mkdir -p server && for dep in \
      aes_gcm argon2 axum chrono flate2 hex hmac ipnet maxminddb \
      mime_guess percent_encoding rand reqwest rusqlite rust_embed serde \
      serde_json serde_yaml sha1 sha2 subtle tokio tokio_stream url; do \
        printf 'use %s as _;\n' "$dep"; \
      done > server/main.rs && printf 'fn main() {}\n' >> server/main.rs \
    && cargo build --release --locked

COPY server ./server
COPY --from=web-builder /app/dist/web ./dist/web
COPY --from=web-builder /app/dist/public ./dist/public

ARG APP_VERSION=""
ARG APP_COMMIT=""
ARG APP_BRANCH=""
ENV APP_VERSION=${APP_VERSION}
ENV APP_COMMIT=${APP_COMMIT}
ENV APP_BRANCH=${APP_BRANCH}

# buildx 自动注入的目标平台；重新声明时不能带默认值，否则会覆盖注入值。
# 仅用于在构建日志中确认多架构构建，构建阶段不做交叉编译。
ARG TARGETPLATFORM
RUN echo "subgate build target: ${TARGETPLATFORM:-unknown}"

RUN cargo build --release --locked

# 3) Minimal runtime image
FROM alpine:3.21 AS runner
LABEL org.opencontainers.image.title="subgate" \
      org.opencontainers.image.description="Subgate — independent subscription conversion protection gateway with request audit, access control, converter hosting and embedded admin console" \
      org.opencontainers.image.source="https://github.com/geekMus/subgate"
RUN apk add --no-cache ca-certificates tzdata

WORKDIR /app
COPY --from=rust-builder /app/target/release/subgate /usr/local/bin/subgate

# Default runtime values shown by Docker/DPanel/Portainer when creating a container.
ENV HOST=0.0.0.0
ENV PORT=27100
ENV ADMIN_HOST=0.0.0.0
ENV ADMIN_PORT=27101
ENV DATA_DIR=/data
ENV TZ=Asia/Shanghai
ENV DOCKER_HOST=unix:///var/run/docker.sock

# 声明镜像内部端口，便于 DPanel 等面板在容器列表显示「内部」端口角标（公网转换入口 27100、管理后台 27101）。
# 注意：DPanel 单容器创建时会按 EXPOSE 自动预填端口行且宿主机端口留空，直接创建会被 Docker 随机分配
# 宿主机端口；不需要对外发布端口时请删除预填的端口行，或手动填写固定宿主机端口。
# 不声明 VOLUME，避免 DPanel 等面板自动生成默认挂载目录；数据目录 /data 与 Docker socket 请按需手动挂载。
EXPOSE 27100 27101

# Zero-config defaults: no ADMIN_PASSWORD is required; release builds use the fixed default admin password
# `password` on startup. Change it immediately after first login in System -> Admin password.
ENTRYPOINT ["/usr/local/bin/subgate"]
