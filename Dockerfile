# 1) Build Vue 3 + Vite frontend
FROM oven/bun:1.3.14-alpine AS web-builder
WORKDIR /app

COPY package.json bun.lock* ./
RUN bun install --frozen-lockfile || bun install

COPY index.html vite.config.ts tsconfig.json tsconfig.web.json ./
COPY src ./src
RUN bun run build:web

# 2) Build Rust single binary with embedded dist/web
FROM rust:alpine AS rust-builder
ARG APP_VERSION=""
ARG APP_COMMIT=""
ARG APP_BRANCH=""
ENV APP_VERSION=${APP_VERSION}
ENV APP_COMMIT=${APP_COMMIT}
ENV APP_BRANCH=${APP_BRANCH}
RUN apk add --no-cache musl-dev gcc make pkgconfig

WORKDIR /app
COPY Cargo.toml Cargo.lock* build.rs ./

# 先编译依赖层：源码改动不会触发依赖重新编译，配合 BuildKit 缓存显著缩短镜像构建时间。
RUN mkdir -p server && printf 'fn main() {}\n' > server/main.rs \
    && cargo build --release --locked

COPY server ./server
COPY --from=web-builder /app/dist/web ./dist/web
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

# 不声明 EXPOSE / VOLUME 元数据：DPanel、Portainer 等面板在创建容器时会据此自动生成
# 随机宿主机端口映射与默认挂载目录。端口与挂载路径仅在 README / docs 中声明，请按需自行映射：
#   端口：27100（公网转换入口）、27101（管理后台）
#   挂载：/data（持久化数据）、/var/run/docker.sock（转换器托管所需的 Docker socket）

# Zero-config defaults: no ADMIN_PASSWORD is required; release builds generate a random admin password
# on startup and print it to container logs (change it later in Settings).
ENTRYPOINT ["/usr/local/bin/subgate"]
