# 开发

从零到能改代码，按顺序做这几步。**动手前必读 [AGENTS.md](../AGENTS.md)（硬规则）；修改 GitHub Actions 前还必须阅读 [docs/operations.md](operations.md)。**

---

## 1. 环境

| 需要 | 版本 | 用途 |
| --- | --- | --- |
| Bun | **≥1.3.14** | 安装前端依赖、构建前端、运行开发与工具脚本 |
| Rust | **stable（edition 2024）** | 构建并测试后端；`rust-embed` 会把 `dist/web` 编译进单个二进制 |
| Docker | 可选 | 验证镜像与内置转换器托管行为，不是运行静态检查的前提 |

```bash
git clone git@github.com:geekMus/subgate.git
cd subgate
bun install --frozen-lockfile
bun run dev
```

`bun run dev` 会同时启动 Vite 开发服务器与 Rust 后端（`cargo run`），并自动设置 `DEV_FRONTEND_URL=http://127.0.0.1:27102`。

默认端口（已在 `vite.config.ts` 中固定，Vite 使用 `strictPort`）：

| 服务 | 地址 | 说明 |
| --- | --- | --- |
| 公网转换入口 | `http://127.0.0.1:27100` | subconverter 兼容公开接口、`/version`、`/healthz` 与公开入口页 |
| 管理后台 / API | `http://127.0.0.1:27101/admin/` | 开发模式 302 跳转到 Vite |
| Vite 开发服务器 | `http://127.0.0.1:27102` | `bun run dev:web` 单独启动时使用 |

也可以分两个终端启动：

```bash
bun run dev:web     # 仅启动 Vite（固定 127.0.0.1:27102）
bun run dev:server  # 仅启动 Rust 后端；未设置 DEV_FRONTEND_URL 时默认跳转到 Vite
```

可参考根目录 [.env.example](../.env.example) 配置本地环境。开发模式（debug 构建）未设置 `ADMIN_PASSWORD` 时默认使用 `pw`；release / Docker 未设置时默认使用固定初始密码 `password`，启动日志与后台会持续提醒修改，首次登录后请立即在后台「系统 → 管理密码」中修改；修改后的密码以加盐哈希保存在数据库。

Vite 代理约定：`/api` 与 `/metrics` 代理到管理端口 `27101`；`/sub`、`/version`、`/convert`、`/getprofile` 等兼容公开路径代理到公网端口 `27100`。显式把 `DEV_FRONTEND_URL` 设为空时使用内嵌的 `dist/web`。

---

## 2. 命令

### 启动与构建

| 命令 | 作用 |
| --- | --- |
| `bun run dev` | 同时启动 Vite 与 Rust 后端（热更新） |
| `bun run dev:web` | 仅启动 Vite 开发服务器 |
| `bun run dev:server` | 仅启动 Rust 后端 |
| `bun run build:web` | 构建前端到 `dist/web` |
| `bun run build:server` | `cargo build --release` |
| `bun run build` | 等价于 `bun run build:web && bun run build:server` |
| `bun run typecheck` | `vue-tsc -p tsconfig.web.json --noEmit` |
| `bun run check:workflows` | 仅校验 GitHub Actions 工作流规则 |
| `bun run check:rust` | Rust Clippy 静态检查（`-D warnings`，禁止告警） |
| `bun run check` | 工作流规则校验 + Vue 类型检查 + 前端构建（不运行 Rust 测试） |
| `bun run test` | 运行 `cargo test`（后端单元 / 集成测试） |

`bun run check` 是完整检查但不包含 Rust 静态检查与测试；提交前必须同时完成 `bun run check`、`bun run check:rust` 与 `bun run test`。

生产模式构建后的手动启动示例：

```bash
cp .env.example .env
./target/release/subgate
```

### 构建前置

由于 `rust-embed` 在编译期嵌入 `dist/web`，干净检出后需要先执行 `bun run build:web`（或 `bun run check`），再执行 `cargo test` / `cargo build --release`。前端修改后必须重新构建前端；置空 `DEV_FRONTEND_URL` 并使用内嵌资源时，还需要重新编译 Rust。直接运行 release 二进制且未设置 `DEV_FRONTEND_URL` 时，后台页面来自编译时内嵌的 `dist/web`，不会热更新。

---

## 3. 提交前必须过闸门

提交前运行以下三项：

```bash
bun run check
bun run check:rust
bun run test
```

按改动类型追加：

| 命令 | 何时运行 |
| --- | --- |
| `bun run check:workflows` | 修改 `.github/workflows/**` 或工作流校验脚本 |
| `bun run typecheck` | 只改前端 / 类型时可单独运行 |
| `bun run build:web` | 只改前端产物时需要刷新 `dist/web` |
| `bun run check:rust` | 只改后端时单独运行 Clippy 静态检查（需已有 `dist/web`） |
| `cargo test` | 只改后端时可单独运行（需已有 `dist/web`） |

- `bun run check` 执行三类检查：`scripts/check-workflows.ts` 工作流规则校验、`vue-tsc` 类型检查、`vite build` 前端构建；不运行单元测试。
- `bun run check:rust` 运行 `cargo clippy --all-targets -- -D warnings`，确保后端与测试代码零 Clippy 告警；需先构建 `dist/web`。
- `bun run test` 当前运行 `cargo test`（覆盖后端单元 / 集成测试）。项目当前没有前端单元测试框架，也没有覆盖率阈值 / 报告上传；如需引入，先与维护者确认并同步更新 `package.json`、文档和 CI。
- [`.github/workflows/quality-checks.yml`](../.github/workflows/quality-checks.yml) 在推送到 `dev` 以及目标分支为 `main` / `dev` 的 PR 时运行：代码正确性检查（`bun run check`）与 Rust 静态检查及单元测试（先构建 `dist/web`，依次运行 `bun run check:rust` 与 `bun run test`，带 Rust 构建缓存）并行执行，最后由 `质量检查门槛` 汇总结果并作为合并门禁。
- [`.github/workflows/publish-image.yml`](../.github/workflows/publish-image.yml) 在 `main` 上监听构建输入变更，按 `Asia/Shanghai` 当天日期自动计算版本（同一天递增修订号），先执行 `bun run check` 与 `bun run test`，通过后才构建 `linux/arm64` 镜像。
- 本地与 CI 都不会自动验证 GitHub Actions 在 GitHub 上的实际运行结果；远端运行情况需在 Actions 页面确认。

---

## 4. 目录与边界

```text
server/          Rust 后端（Axum、SQLite、上游代理、管理 API、版本与静态资源嵌入）
src/web/         Vue 3 管理后台与后台页面
src/shared/      前后端共享类型
scripts/         开发启动脚本（dev.ts / dev-server.ts）与工作流校验脚本（check-workflows.ts）
docs/            使用、部署、开发与运维文档（索引见 docs/README.md）
.github/         GitHub Actions 工作流、Issue / PR 模板与 Release 分类配置
build.rs         注入版本号、提交号、分支、构建时间与发布标记
Dockerfile / docker-compose*.yml  linux/arm64 镜像构建与双端口部署配置
```

| 状态 / 范围 | 路径 | 约定 |
| --- | --- | --- |
| 后端 | `server/` | Rust 单元测试当前以内联 `#[cfg(test)]` 模块为主；新增集成测试放 `server/tests/` |
| 前端 | `src/web/` | Vue 3 后台页面；当前未配置独立单元测试框架 |
| 共享类型 | `src/shared/types.ts` | 与后端返回模型变更必须前后端同步 |
| 版本链路 | `build.rs` → `server/app.rs` / `server/admin.rs` → `src/web/project.ts` / `App.vue` / `LoginView.vue` | 修改时必须保持一致并更新相关测试 |
| 构建产物 | `dist/web`、`target/` | 编译 Rust 的必需前置 `dist/web` 由 `bun run build:web` 生成；不提交 `target/`、`dist/`、`node_modules/` |
| 部署与配置 | `.env.example`、`docker-compose*.yml`、`Dockerfile`、`AGENTS.md`、`docs/`、`.github/workflows/` | 修改环境变量、配置、API、数据库结构、Docker 或工作流时必须同步更新相关文档 |

不要将密码、Token、Cookie、真实订阅地址、生产数据或个人信息写入代码、测试快照、日志或提交记录。

---

## 5. 改哪里

| 想做的事 | 落点 |
| --- | --- |
| 改后端核心 / 管理 API | `server/app.rs`、`server/admin.rs` 等 Rust 模块与对应内联测试 |
| 改管理后台页面 | `src/web/components/**`、`src/web/App.vue`、`src/web/style.css` |
| 改前后端共享类型 | `src/shared/types.ts` 与后端序列化模型同步修改 |
| 改版本号 / 版本信息展示 | `build.rs` 与版本链路相关文件，并更新测试 |
| 新增或修改环境变量 / 配置 / API / 数据库结构 | 同步更新 `README.md`、`README_EN.md`、`docs/GUIDE.md`、`.env.example` 等 |
| 改 Docker / 发布 / 版本规则 | 同步更新 `README.md`、`docs/DEPLOY.md`、`docs/operations.md`、`docs/GUIDE.md` |
| 改 GitHub Actions | 先读 [AGENTS.md](../AGENTS.md) 与 [docs/operations.md](operations.md)，并运行 `bun run check:workflows` |
| 改界面 | 完成后使用真实浏览器或现有验收脚本验证实际渲染、控制台输出与关键交互；验收基线见 [AGENTS.md](../AGENTS.md)「界面迭代重点与验收基线」 |

界面改动必须检查桌面（≥1024px）、平板（640–1023px）、手机（≤639px）以及短视口，覆盖亮 / 暗主题及受影响弹窗，并把未验证项写入回复。

---

## 6. 提交与分支

| 分支 | 用途 |
| --- | --- |
| `main` | 受保护的发布分支，只通过 Pull Request 合入；合并到 `main` 后自动同步回 `dev` |
| `dev` | 日常开发主线，所有代码、文档、配置与工作流改动都在 `dev` 进行 |

- 长期保留的分支只有 `main` 与 `dev`；除非维护者明确要求，不要创建、恢复或建议新增长期分支。
- 每次开始工作前先同步 `dev` 最新内容；不要依赖旧对话中的文件内容或 SHA。
- 提交信息使用中文描述并遵循 Conventional Commits：`type(scope): 中文描述`，例如 `fix(proxy): 修复上游超时切换逻辑`；一次提交聚焦一个完整变更。
- 改行为要同步改文档，放在同一个提交里；每次任务完成后直接提交，不需要再询问维护者（除非明确要求暂不提交）。
- 向 `dev` 提交 PR 前，`main-inclusion.yml` 会检查当前分支是否包含最新 `main`（兼容 Squash Merge）；目标为 `main` 的 PR 合并后，`sync-main-to-dev.yml` 会自动把最新 `main` 合并回 `dev`。

完整规则见 [AGENTS.md](../AGENTS.md) 与 [CONTRIBUTING.md](../CONTRIBUTING.md)。

---

## 7. 构建与发版

- 镜像发布版本由发布工作流按 `Asia/Shanghai` 当天日期自动计算（`YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`），并通过 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 传入 Docker 构建；`package.json` 不再声明 `version`，镜像版本完全由工作流自动计算。
- 本地开发构建不读取 `package.json` 版本，仍按 `build.rs` 的优先级解析：`APP_VERSION` → 根目录 `VERSION` 文件 → 与当前提交精确匹配的日期 git tag（如 `v2026.12.19`）→ 当前日期 `+dev`；提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，其次取 git，缺失时为 `unknown`。
- 发布镜像必须由工作流传入上述构建参数，避免回退成 `dev`。
- 发布校验、GHCR 版本标签比较与运维步骤见 [docs/operations.md](operations.md)；生产部署见 [docs/DEPLOY.md](DEPLOY.md)。

---

## 专题文档

架构、配置、接口、发布与协作规范统一索引在 [docs/README.md](README.md)，不在本文重复维护。常用的几个直达：

| 文档 | 内容 |
| --- | --- |
| [docs/GUIDE.md](GUIDE.md) | 功能、配置项、后台页面、管理 API、指标与告警 |
| [docs/DEPLOY.md](DEPLOY.md) | 生产部署：Docker Compose、`docker run`、DPanel、升级与安全边界 |
| [docs/operations.md](operations.md) | 发布、版本规则、转换器托管运维、GitHub 仓库与工作流规范 |
| [AGENTS.md](../AGENTS.md) | 硬规则与界面验收基线 |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | 人类贡献者指南 |
| [SECURITY.md](../SECURITY.md) | 安全策略与漏洞报告方式 |
