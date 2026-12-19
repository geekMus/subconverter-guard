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
LABEL org.opencontainers.image.title="subconverter-guard" \
      org.opencontainers.image.description="Subconverter monitoring gateway with embedded admin console" \
      org.opencontainers.image.source="https://github.com/geekMus/subconverter-guard"
RUN apk add --no-cache ca-certificates tzdata

WORKDIR /app
COPY --from=rust-builder /app/target/release/subconverter-guard /usr/local/bin/subconverter-guard

ENV HOST=0.0.0.0
ENV PORT=27100
ENV ADMIN_HOST=0.0.0.0
ENV ADMIN_PORT=27101
ENV DATA_DIR=/data

# Persist data with an explicit host path bind mount at runtime, e.g.
#   -v /opt/subconverter-guard/data:/data
# No VOLUME is declared so Docker never creates an implicit named/anonymous volume.
# Declare container ports for Docker/panel discovery. EXPOSE is metadata only;
# publishing to the host still requires explicit -p or docker-compose.ports.yml.
# Public entry defaults to 27100, admin console to 27101.
EXPOSE 27100 27101

# Zero-config defaults: no ADMIN_PASSWORD is required; release builds generate a random admin password
# on startup and print it to container logs (change it later in Settings).
ENTRYPOINT ["/usr/local/bin/subconverter-guard"]
