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
RUN apk add --no-cache musl-dev gcc make pkgconfig

WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY server ./server
COPY --from=web-builder /app/dist/web ./dist/web

RUN cargo build --release

# 3) Minimal runtime image
FROM alpine:3.21 AS runner
RUN apk add --no-cache ca-certificates tzdata

WORKDIR /app
COPY --from=rust-builder /app/target/release/subconverter-guard /usr/local/bin/subconverter-guard

ENV HOST=0.0.0.0
ENV PORT=8080
ENV DATA_DIR=/data

VOLUME ["/data"]
EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/subconverter-guard"]
