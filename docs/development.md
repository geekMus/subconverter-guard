# 开发指南

动手前请先阅读 [AGENTS.md](../AGENTS.md)；修改工作流前同时阅读 [operations.md](operations.md)。

> 初始管理密码：release / Docker 为 `password`，本地开发模式（debug）为 `pw`（未设置 `ADMIN_PASSWORD` 时生效）。

## 1. 环境与启动

依赖：Bun ≥ 1.3.14、Rust stable（edition 2024）、Docker（可选）。

```bash
git clone git@github.com:geekMus/subgate.git
cd subgate
bun install --frozen-lockfile
bun run dev
```

`bun run dev` 启动四个端口：
- `http://127.0.0.1:27100`：公网入口（反代公开页 Vite）
- `http://127.0.0.1:27101/admin/`：管理后台与 API（跳转管理端 Vite）
- `http://127.0.0.1:27102` / `27103`：管理端 / 公开页 Vite 热更新

前端改动热更新，Rust 改动自动重编重启。将 `DEV_FRONTEND_URL` / `DEV_PUBLIC_URL` 设为空可验证内嵌产物；仅本机访问可设 `ADMIN_HOST=127.0.0.1`。

## 2. 常用命令与提交前闸门

| 命令 | 作用 |
| --- | --- |
| `bun run dev` | 前后端一键开发 |
| `bun run build:web` / `build:server` / `build` | 构建前端 / Rust release / 全量构建 |
| `bun run typecheck` | `vue-tsc --noEmit` |
| `bun run check:i18n` / `check:workflows` | i18n 完整性与工作流规则校验 |
| `bun run check:rust` | `cargo clippy --all-targets -- -D warnings` |
| `bun run check` | i18n + workflows + typecheck + build:web |
| `bun run test` | `cargo test` |

> `rust-embed` 在编译期嵌入 `dist/web` 与 `dist/public`，干净检出须先运行 `bun run build:web` 再跑 `cargo test` 或 `cargo build`。

提交前必须全部通过：

```bash
bun run check && bun run check:rust && bun run test
```

## 3. 前端约定

- **国际化**：使用 `@shared/i18n` 的 `t("中文源文案", params)`；英文词典在 `src/shared/i18n.en.ts`、`src/web/i18n/parts/*.ts`、`src/public/i18n/messages.ts`，后端在 `server/i18n_messages.json`。新增文案后 `bun run check:i18n` 必须 0 报错。
- **移动端输入法**：非文本交互不得触发可编辑输入框聚焦或弹出软键盘；禁用 `autofocus`；选择器统一经 `src/web/touchInputGuard.ts` 守卫。
- **Markdown 与时间选择**：公告渲染统一走 `src/shared/markdown.ts`（`html: false`），时间选择使用 `DateTimePicker.vue`（Reka UI，禁用原生 `datetime-local`）。
- **弹出层间距**：所有锚定弹层与触发元素间距统一为 `8px`（`POPUP_OFFSET` / `--st-popup-offset` / `--pub-popup-offset`）。
- **界面验收**：检查桌面（≥1024px）、平板（640–1023px）、手机（≤639px）及亮/暗主题，确认无挤压、无滚动链异常且移动端非文本点击不聚焦输入框。

## 4. 目录结构

| 目录 | 内容 |
| --- | --- |
| `server/` | Rust 后端（`app.rs`、`admin.rs`、`config.rs`、`db.rs`、`secure_store.rs`、`rule_center.rs`、`region_policy.rs`、`node_mask.rs`、`aggregation.rs`、`converters.rs`、`star_gate.rs`、`net_guard.rs`、`net_proxy.rs` 等）及单元/集成测试 |
| `src/web/` | 管理后台 Vue 3 页面、组件与样式 |
| `src/public/` | 公开转换页 Vue 3 独立应用 |
| `src/shared/` | 前后端共享类型、i18n 与 Markdown 渲染 |
| `scripts/` | 开发启动与 `check-i18n` / `check-workflows` 校验脚本 |
| `docs/` | 部署、使用、规则引擎、Star 验证与运维文档 |

## 5. 分支与提交

- 长期分支仅 `main` 与 `dev`；所有改动在 `dev` 进行，`main` 仅通过 PR 合入。
- 提交格式采用中文 Conventional Commits：`type(scope): 中文描述`。改动行为、环境变量、API 或工作流时须在同一提交同步更新对应文档。
