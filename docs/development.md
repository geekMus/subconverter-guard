# 开发指南

## 环境要求

- [Bun](https://bun.sh/) `>=1.3.14`：安装前端依赖、构建前端、运行工具脚本与开发启动脚本。
- Rust stable（支持 edition 2024）：构建并测试后端；`rust-embed` 会把 `dist/web` 编译进单个二进制。
- Docker 可选：用于验证镜像行为，不是运行静态检查的前提。

## 分支与协作流程

- 长期保留的分支只有 `main` 与 `dev`；日常开发、文档与工作流改动都在 `dev` 进行。
- `main` 仅通过 Pull Request 合入；目标为 `main` 的 PR 合并后，`sync-main-to-dev.yml` 会自动把最新 `main` 合并回 `dev`。
- 向 `dev` 提交 PR 前，`main-inclusion.yml` 会检查当前分支是否包含最新 `main`（兼容 Squash Merge）。
- 修改 GitHub Actions 前必须先阅读 [AGENTS.md](../AGENTS.md) 与 [运维与发布](operations.md)。

## 启动开发环境

```bash
bun install --frozen-lockfile
bun run dev
```

`bun run dev` 会同时启动 Vite 开发服务器与 Rust 后端（`cargo run`），并自动设置 `DEV_FRONTEND_URL=http://127.0.0.1:27102`。

默认端口（本项目专用，已在 `vite.config.ts` 中固定）：

- 公网转换入口：`http://127.0.0.1:27100`
- 管理后台/API：`http://127.0.0.1:27101/admin/`（开发模式会 302 跳转到 Vite）
- Vite 开发服务器：`http://127.0.0.1:27102`（`strictPort: true`）

也可以分两个终端启动：

```bash
bun run dev:web     # 仅启动 Vite 开发服务器（固定 127.0.0.1:27102）
bun run dev:server  # 仅启动 Rust 后端；未设置 DEV_FRONTEND_URL 时默认跳转到 Vite
```

可参考根目录 [.env.example](../.env.example) 配置本地环境。开发模式（debug 构建）未设置 `ADMIN_PASSWORD` 时默认使用 `pw`；release/Docker 未设置时会生成随机初始密码并输出到日志，登录后可在后台「设置 → 管理密码」修改；修改后的密码以加盐哈希保存在数据库。Vite 代理约定：`/api` 与 `/metrics` 代理到管理端口 `27101`，`/sub`、`/version`、`/convert`、`/getprofile` 等原版公开路径代理到公网端口 `27100`。

## 常用命令

```bash
# 完整检查：工作流规则校验 + Vue 类型检查 + 前端构建（不运行 Rust 测试）
bun run check

# 仅校验 GitHub Actions 工作流规则
bun run check:workflows

# Vue/TypeScript 类型检查
bun run typecheck

# Rust 单元测试
bun run test

# 构建前端与 release 二进制
bun run build          # 等价于 bun run build:web && bun run build:server

# 分别构建
bun run build:web
bun run build:server

# 生产模式构建后的手动启动示例
cp .env.example .env
./target/release/subconverter-guard
```

由于 `rust-embed` 在编译期嵌入 `dist/web`，干净检出后需要先执行 `bun run build:web`（或 `bun run check`），再执行 `cargo test` / `cargo build --release`。前端修改后必须重新构建前端；置空 `DEV_FRONTEND_URL` 并使用内嵌资源时，还需要重新编译 Rust。

## 检查范围与 CI 对应关系

- `bun run check` 执行三类检查：`scripts/check-workflows.ts` 工作流规则校验、`vue-tsc` 类型检查、`vite build` 前端构建；不运行单元测试。
- `bun run test` 当前运行 `cargo test`（覆盖后端单元/集成测试）。项目当前没有前端单元测试框架，也没有覆盖率阈值/报告上传。
- `.github/workflows/quality-checks.yml` 在推送到 `dev` 以及目标分支为 `main` / `dev` 的 PR 时运行：阶段 1 为代码正确性检查（`bun run check`），阶段 2 为 Rust 单元测试（先构建 `dist/web` 再运行 `cargo test`），阶段 3 的 `质量检查门槛` 汇总结果并作为合并门禁。
- `.github/workflows/publish-image.yml` 在 `main` 上监听构建输入变更，按 `Asia/Shanghai` 当天日期自动计算版本（同一天递增修订号），先执行 `bun run check` 与 `bun run test`，通过后才构建 `linux/arm64` 镜像。
- 本地与 CI 都不会自动验证 GitHub Actions 在 GitHub 上的实际运行结果；远端运行情况需在 Actions 页面确认。

## 项目结构

- `server/`：Rust 后端（Axum、SQLite、上游代理、管理 API、版本与静态资源嵌入）。
- `src/web/`：Vue 3 前端与后台页面；`src/shared/`：前后端共享类型。
- `scripts/`：开发启动脚本（`dev.ts` / `dev-server.ts`）与工作流校验脚本（`check-workflows.ts`）。
- `docs/`：`GUIDE.md`（功能、配置、API 与部署）、`development.md`（开发）、`operations.md`（发布、运维与仓库工作流）。
- `.github/`：GitHub Actions 工作流、Issue/PR 模板与 Release 分类配置。
- `build.rs`：注入版本号、提交号、分支、构建时间与发布标记；版本解析优先级为 `APP_VERSION` → 根目录 `VERSION` 文件 → 与当前提交精确匹配的日期 git tag → 当前日期 `+dev`；提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，其次取 git，缺失时为 `unknown`。
- `Dockerfile` / `docker-compose.yml`：`linux/arm64` 镜像构建与双端口部署配置。

## 版本与发布

- 镜像发布版本由发布工作流按 `Asia/Shanghai` 当天日期自动计算（`YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`），并通过 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 传入 Docker 构建；`package.json` 不再声明 `version`，镜像版本完全由工作流自动计算。
- 本地开发构建不读取 `package.json` 版本，仍按 `build.rs` 的优先级解析；没有发布 tag 或未传 `APP_VERSION` 时显示 `YYYY.MM.DD+dev`（发布镜像必须由工作流传入上述构建参数，避免回退成 `dev`）。
- 发布校验、GHCR latest 比较与运维步骤见 [docs/operations.md](operations.md)。
