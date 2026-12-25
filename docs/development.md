# 开发

从零到能改代码的入口。**动手前必读 [AGENTS.md](../AGENTS.md)**；修改 `.github/workflows/**` 前还必须阅读 [operations.md](operations.md)。

---

## 1. 环境与启动

| 需要 | 版本 | 用途 |
| --- | --- | --- |
| Bun | **≥1.3.14** | 依赖、前端构建、开发与工具脚本 |
| Rust | **stable（edition 2024）** | 后端构建与测试；`rust-embed` 把 `dist/web` / `dist/public` 编进单个二进制 |
| Docker | 可选 | 验证镜像与托管转换器 |

```bash
git clone git@github.com:geekMus/subgate.git
cd subgate
bun install --frozen-lockfile
bun run dev      # 开发模式默认管理密码：pw
```

`bun run dev` 同时启动管理后台 Vite（`27102`）、公开页 Vite（`27103`）与 Rust 后端（自动构建并守护 `target/debug/subgate`）：

| 地址 | 说明 |
| --- | --- |
| `http://127.0.0.1:27100` | 公开入口：公开页（反向代理到 27103）、`/d/<code>`、兼容公开接口、`/version`、`/healthz` |
| `http://127.0.0.1:27101/admin/` | 管理后台与 API（302 跳转到 Vite，跟随访问 Host） |
| `http://127.0.0.1:27102` | 管理后台 Vite（`dev:web`） |
| `http://127.0.0.1:27103/ui/` | 公开页 Vite（`dev:public`），代理 `/sub`、`/d`、`/api/public` 到 27100 |

开发模式（debug）未设置 `ADMIN_PASSWORD` 时默认管理密码为 `pw`；release / Docker 未设置时默认使用固定初始密码 `password`，登录后请在「安全与维护 → 管理密码」修改，数据库中的 Argon2id 哈希优先。

改 `src/web/**`、`src/public/**` 会热更新；改 `server/**`、`build.rs`、`Cargo.*` 会自动重新构建并重启后端，无需手动重启。把 `DEV_FRONTEND_URL` / `DEV_PUBLIC_URL` 显式设为空时改用内嵌 `dist/*`。开发默认把 `ADMIN_HOST` 设为 `0.0.0.0`（局域网可访问），需要仅本机时设 `ADMIN_HOST=127.0.0.1`。

Vite 代理：管理后台的 `/api`、`/metrics` → `27101`；兼容公开路径与 `/d`、`/api/public` → `27100`。

---

## 2. 命令

| 命令 | 作用 |
| --- | --- |
| `bun run dev` | Vite + Rust 后端一键开发 |
| `bun run dev:web` / `dev:public` / `dev:server` | 单独启动管理后台 Vite / 公开页 Vite / 后端 |
| `bun run build:web` | 构建 `dist/web` 与 `dist/public` |
| `bun run build:server` / `build` | `cargo build --release` / 先前端后后端 |
| `bun run typecheck` | `vue-tsc --noEmit` |
| `bun run check:i18n` | 中英词库覆盖、占位符一致性与源码残留中文 |
| `bun run check:workflows` | 工作流触发器、job 条件、action 版本与并发配置 |
| `bun run check:rust` | `cargo clippy --all-targets -- -D warnings` |
| `bun run check` | i18n + 工作流 + 类型检查 + 前端构建（不含 Rust） |
| `bun run test` | `cargo test` |

**构建前置**：`rust-embed` 在编译期嵌入 `dist/web` 与 `dist/public`，干净检出先跑 `bun run build:web`（或 `bun run check`）再跑 `cargo test` / `cargo build --release`。release 二进制不读取 `.env`，环境变量需显式提供。

---

## 3. 提交前闸门

```bash
bun run check
bun run check:rust
bun run test
```

- 改工作流或校验脚本时追加 `bun run check:workflows`；只改前端可只跑 `typecheck` / `build:web`；只改后端在已有 `dist/*` 时跑 `check:rust` / `cargo test`。
- 未配置前端单元测试框架与覆盖率阈值；引入前先与维护者确认并同步 `package.json`、文档与 CI。
- CI：`quality-checks.yml` 在推送 `dev` 与面向 `main` / `dev` 的 PR 上跑 `bun run check` 与 Rust 静态检查 / 单元测试，由 `质量检查门槛` 汇总；`publish-image.yml` 在 `main` 上先跑 `bun run check` 与 `bun run test` 再构建镜像。本地与 CI 都不会自动核验远端 Actions 结果，需在 Actions 页面确认。

---

## 4. 国际化与界面约定

- 前端统一用 `@shared/i18n` 的 `t("中文源文案", params)`：中文即源码键，英文词典在 `src/shared/i18n.en.ts`、`src/web/i18n/parts/*.ts`、`src/public/i18n/messages.ts`。
- 后端面向界面的文案在 `server/i18n_messages.json`，由 `server/i18n.rs` 按 `Accept-Language` 本地化。
- 新增文案后跑 `bun run check:i18n`（已包含在 `bun run check` 内），`缺失翻译` / `校验问题` 必须为 0。
- **移动端输入法定律**：任何非文本输入交互（打开弹窗 / 抽屉 / 菜单 / 折叠区 / 标签页、点击按钮 / 开关 / 选择器 / 筛选项）都不得让可编辑 `input` / `textarea` 获得焦点；不要加 `autofocus`，校验失败只滚动定位。Element Plus 选择器统一由 `src/web/touchInputGuard.ts` 接管（后台与公开页入口均已安装），新增下拉 / 弹层需复用该守卫。
- **界面验收**：桌面（≥1024px）、平板（640–1023px）、手机（≤639px）与短视口；覆盖亮 / 暗主题与受影响弹窗；检查表格与卡片高度、弹窗尺寸、元素挤压、间距对齐、滚动链与过渡，并在手机视口确认 `document.activeElement` 不是可编辑输入框。类型检查通过不等于界面验证通过。

---

## 5. 目录与边界

```text
server/          Rust 后端（Axum、SQLite、上游代理、管理 API、静态资源嵌入）
src/web/         Vue 3 管理后台
src/public/      Vue 3 公开页（构建到 dist/public，经 /ui/ 提供）
src/shared/      前后端共享类型与词条
scripts/         开发启动、工作流校验与 i18n 校验脚本
docs/            使用、部署、开发与运维文档
.github/         GitHub Actions 工作流与模板
build.rs         注入版本号、提交号、分支与构建时间
Dockerfile / Dockerfile.cross / docker-compose*.yml  多架构（amd64 / arm64 / 386 / armv7）镜像与双端口部署配置
```

| 范围 | 约定 |
| --- | --- |
| 后端 `server/` | 单元测试以内联 `#[cfg(test)]` 为主；集成测试放 `server/tests/`；安全出站策略在 `net_guard.rs`，后端适配器契约在 `backend_adapter.rs`，模糊测试在 `fuzz_tests.rs` |
| 前端 `src/web/`、`src/public/` | 无独立单元测试框架；公开页样式独立于后台 |
| 共享类型 | `src/shared/types.ts` 必须与后端返回模型同步 |
| 版本链路 | `build.rs` → `server/app.rs` / `admin.rs` → `src/web/project.ts` / `App.vue` / `LoginView.vue`，修改时保持一致并更新测试 |
| 构建产物 | `dist/web`、`dist/public`、`target/` 不提交 |
| 配置与文档 | 改环境变量 / 配置 / API / 数据库 / Docker / 工作流时同步更新对应文档 |

不要将密码、Token、Cookie、真实订阅链接、生产数据或个人信息写入代码、测试快照、日志或提交记录。

---

## 6. 实现要点

| 主题 | 位置与要点 |
| --- | --- |
| 网络代理 | `server/net_proxy.rs`：`proxyMode`（`system` / `direct` / `proxy`）决定出站，`ResolvedProxy::from_mode` + `apply_proxy` 供启动、保存与检测复用；`POST /api/admin/network/proxy-check` 用草稿参数访问固定 IP 回显服务（Cloudflare trace → ipify 回退），只返回公网出口 IP、来源、耗时、错误与内置归属地结果（国家 / 地区 / 城市 / 运营商 / ASN），同时返回系统代理环境变量，不探测业务站点；回环 / 内网 / Docker 始终直连 |
| 规则中心 | `server/rule_center.rs` + `server/rule_center_keywords.json`：INI 解析与动态渲染、校验、Clash 预览与路由测试、规则 CRUD / 发布、预设规则恢复、统一检验引擎；规则持久化在 settings `dynamicRules`，默认规则 `subgate-default`（「CM 动态增强规则」）可编辑可删除，`restore_preset_rule` 负责重建 / 重置并重新加入规则配置；发布规则走 `/__sg/rules/<id>.ini`（ETag + 304），名称上限 200 |
| 公告与 Markdown | `server/models.rs` 的 `announcements` 校验、生效过滤与内容指纹；`AnnouncementsView.vue` 负责 CRUD / 时间窗 / 预览；`MarkdownEditor.vue` 封装 md-editor-v3（移动端仅预览 / 目录）；`MarkdownView.vue` 与 `src/shared/markdown.ts` 用 markdown-it 安全渲染；`DateTimePicker.vue` 用 Reka UI 日历 + 小时 / 分钟选择器 |
| 公告前端加载 | 公开页仅在确有公告时动态加载 `src/shared/markdown.ts`；后台编辑器通过 `defineAsyncComponent` 在打开公告弹窗时加载；`vite.config.ts` 将 Markdown / 编辑器 / Reka 从首屏 vendor 拆出，并用空实现替换 `@codemirror/language-data` |
| 规则前端 | `RuleManagerView.vue`（四个标签：规则内容 / 动态能力 / 校验 / 预览）、`RulePolicyEditor.vue`、`RuleInspectView.vue`；报告组件 `rule-inspect/RuleInspectWorkbench.vue`、`RuleInspectReport.vue`、`RuleInspectReportDialog.vue`、`rule-inspect.css`，后台与公开页共用；移动端报告弹窗为带 12px 边距的近满屏弹窗 |
| 地区策略 | `server/regions.json` + `regions.rs`（ISO 3166-1 250 条词表）、`region_policy.rs`（地区组重建、选择器策略、幂等）、`node_geo.rs`（DNS 与归属地补位、2 秒预算）；诊断仅保存在内存队列（≤24 条） |
| 节点脱敏 | `node_mask.rs`：请求级假订阅统前缀 `sgmask-`、回调凭证 128 位 / 120 秒 TTL / 最多 256 条或 32 MiB；仅支持 `/sub` 与 `/d/<code>`，其余路径在脱敏模式下拒绝；残留假值返回 502 失败关闭；`/__sg/f/<token>` 无需登录、不写日志、不进黑名单与限流 |
| 聚合订阅 | `aggregation.rs`：订阅源抓取与解析、聚合分组生成、`/agg/<token>` 只读输出；默认刷新 360 分钟、最小 1 分钟 |
| 性能 | `regions.rs` 用 `OnceLock` 预建词表索引；`cache.rs` 用 `BTreeMap` 维护淘汰顺序；SQLite 启动时创建 `idx_logs_subscription_ts` 部分索引；英文词条按需加载；Markdown 渲染与列表摘要带缓存，Markdown / 编辑器 / Reka 依赖按需拆包 |
| 托管转换器 | `converters.rs`：Docker Engine API、蓝绿更新与回滚、自动更新、容器配置（网络 / 挂载 / 端口 / DNS / Hosts / 环境变量 / 重启策略） |

---

## 7. 改哪里

| 想做的事 | 落点 |
| --- | --- |
| 后端核心 / 管理 API | `server/app.rs`、`server/admin.rs` 等模块与对应测试 |
| 管理后台页面 | `src/web/components/**`、`src/web/App.vue`、`src/web/style.css` |
| 共享类型 | `src/shared/types.ts` 与后端序列化模型同步改 |
| 版本号与版本展示 | `build.rs` 与版本链路文件，并更新测试 |
| 环境变量 / 配置 / API / 数据库 | 同步更新 `README.md`、`README_EN.md`、`docs/GUIDE.md`、`.env.example` |
| 公告 / Markdown / 时间选择 | `server/models.rs`、`AnnouncementsView.vue`、`MarkdownEditor.vue`、`MarkdownView.vue`、`src/shared/markdown.ts`、`DateTimePicker.vue`；同步更新 README 与 GUIDE 的公告章节 |
| Docker / 发布 / 版本规则 | 同步更新 `README.md`、`README_EN.md`、`docs/DEPLOY.md`、`docs/operations.md`、`docs/GUIDE.md` |
| GitHub Actions | 先读 [AGENTS.md](../AGENTS.md) 与 [operations.md](operations.md)，跑 `bun run check:workflows` |

---

## 8. 分支与提交

- 长期分支只有 `main` 与 `dev`：所有改动在 `dev` 进行，`main` 仅通过 PR 合入，合并后自动同步回 `dev`。
- 开始前先同步 `dev` 最新内容，不依赖旧对话里的文件内容或 SHA。
- 提交信息用中文 Conventional Commits：`type(scope): 中文描述`；一次提交聚焦一个变更，改行为同步改文档并放在同一提交。
- `main-inclusion.yml` 要求 PR 分支包含最新 `main`（兼容 Squash Merge）。

完整规则见 [AGENTS.md](../AGENTS.md) 与 [CONTRIBUTING.md](../CONTRIBUTING.md)。

---

## 9. 构建与发版

- 发布版本由工作流按 `Asia/Shanghai` 当天日期计算（`YYYY.MM.DD`，同日递增 `.N`），通过 `APP_VERSION` / `APP_COMMIT` / `APP_BRANCH` 注入镜像；`package.json` 不声明 `version`。
- 本地构建优先级：`APP_VERSION` → 根目录 `VERSION` → 精确匹配当前提交的日期 tag → 当天 `+dev`；提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，缺失为 `unknown`。
- 发布校验与运维步骤见 [operations.md](operations.md)，生产部署见 [DEPLOY.md](DEPLOY.md)。
