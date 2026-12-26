# 开发

从零到能改代码的入口。**动手前必读 [AGENTS.md](../AGENTS.md)**；修改 `.github/workflows/**` 前还必须阅读 [operations.md](operations.md)。

## 1. 环境

| 需要 | 版本 | 用途 |
| --- | --- | --- |
| Bun | ≥1.3.14 | 依赖、前端构建、开发与工具脚本 |
| Rust | stable（edition 2024） | 后端构建与测试；`rust-embed` 把 `dist/web` / `dist/public` 编进单个二进制 |
| Docker | 可选 | 验证镜像与托管转换器；本机没有 Docker 时可依赖 PR 的多架构构建校验 |

```bash
git clone git@github.com:geekMus/subgate.git
cd subgate
bun install --frozen-lockfile
bun run dev      # 开发模式默认管理密码：pw
```

`bun run dev` 同时启动管理后台 Vite（`27102`）、公开页 Vite（`27103`）与 Rust 后端（自动构建并守护 `target/debug/subgate`）：

| 地址 | 说明 |
| --- | --- |
| `http://127.0.0.1:27100` | 公开入口：公开页（反代到 27103）、`/d/<code>`、兼容公开接口、`/version`、`/healthz` |
| `http://127.0.0.1:27101/admin/` | 管理后台与 API（302 跳转到 Vite，跟随访问 Host） |
| `http://127.0.0.1:27102` | 管理后台 Vite（`dev:web`） |
| `http://127.0.0.1:27103/ui/` | 公开页 Vite（`dev:public`），代理 `/sub`、`/d`、`/api/public` 到 27100 |

开发模式（debug）未设置 `ADMIN_PASSWORD` 时默认管理密码为 `pw`；release / Docker 未设置时使用固定初始密码，登录后请在「安全与维护 → 管理密码」修改，数据库中的密码哈希优先。

修改 `src/web/**`、`src/public/**` 会热更新；修改 `server/**`、`build.rs`、`Cargo.*` 会自动重新构建并重启后端。把 `DEV_FRONTEND_URL` / `DEV_PUBLIC_URL` 显式设为空时改用内嵌 `dist/*`。开发默认把 `ADMIN_HOST` 设为 `0.0.0.0`（局域网可访问），需要仅本机时设 `ADMIN_HOST=127.0.0.1`。

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即修改）。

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

## 3. 提交前闸门

```bash
bun run check
bun run check:rust
bun run test
```

- 改工作流或校验脚本时追加 `bun run check:workflows`；只改前端可只跑 `typecheck` / `build:web`；只改后端在已有 `dist/*` 时跑 `check:rust` / `cargo test`。
- 项目没有前端单元测试框架与覆盖率阈值；引入前先与维护者确认并同步 `package.json`、文档与 CI。不要为凑覆盖率删除或跳过测试。
- CI：`quality-checks.yml` 在推送 `dev` 与面向 `main` / `dev` 的 PR 上跑 `bun run check` 与 Rust 静态检查 / 单元测试，由 `质量检查门槛` 汇总；`publish-image.yml` 在 `main` 上先跑 `bun run check` 与 `bun run test` 再构建镜像。本地与 CI 都不会自动核验远端 Actions 结果，需在 Actions 页面确认。

## 4. 前端约定

- **国际化**：统一用 `@shared/i18n` 的 `t("中文源文案", params)`；中文即源码键，英文词典在 `src/shared/i18n.en.ts`、`src/web/i18n/parts/*.ts`、`src/public/i18n/messages.ts`。后端文案在 `server/i18n_messages.json`，由 `server/i18n.rs` 按 `Accept-Language` 本地化。新增文案后跑 `bun run check:i18n`，缺失翻译与校验问题必须为 0。
- **移动端输入法**：任何非文本输入交互（打开弹窗 / 抽屉 / 菜单 / 折叠区 / 标签页、点击按钮 / 开关 / 选择器 / 筛选项）都不得让可编辑 `input` / `textarea` 获得焦点或触发软键盘；不要加 `autofocus`，校验失败只滚动定位。Element Plus 选择器统一由 `src/web/touchInputGuard.ts` 接管；新增可筛选 / 可创建选择器不得绕过该守卫。
- **Markdown**：公告渲染统一走 `src/shared/markdown.ts`（markdown-it，`html:false`，链接白名单），不要自行拼接 HTML；后台编辑器 `MarkdownEditor.vue` 封装 md-editor-v3，移动端只保留预览 / 目录。
- **时间选择**：公告等场景使用 `DateTimePicker.vue`（Reka UI 日历 + 小时 / 分钟选择器），不要使用原生 `datetime-local`；弹层由 Teleport 渲染，样式需使用唯一前缀而不是 scoped。
- **弹出层间距**：下拉框、气泡确认 / 说明、筛选字段、颜色面板、日期面板及其时分下拉、分页条数下拉与工具栏下拉等锚定弹出层，与触发元素的间距统一为 8px（`POPUP_OFFSET` / `--st-popup-offset` / `--pub-popup-offset`）。Element Plus 的默认偏移在入口通过 `src/web/popupOffset.ts` 收口；显式传 `:offset` / `:side-offset` 时使用 `POPUP_OFFSET`，自定义菜单使用对应 CSS 变量，不要单独写死其他数值。
- **界面验收**：桌面（≥1024px）、平板（640–1023px）、手机（≤639px）与短视口；覆盖亮 / 暗主题、受影响弹窗与关键交互；检查表格与卡片高度、弹窗尺寸、元素挤压、间距对齐、滚动链与过渡，并在手机视口确认 `document.activeElement` 不是可编辑输入框。类型检查通过不等于界面验证通过。

## 5. 目录与落点

| 路径 | 内容 |
| --- | --- |
| `server/` | Rust 后端、管理 API、模型、数据库与测试（内联 `#[cfg(test)]`，集成测试在 `server/tests/`） |
| `src/web/` | 管理后台 Vue 3、组件、样式与 i18n |
| `src/public/` | 公开页 Vue 3、独立样式与 i18n |
| `src/shared/` | 前后端共享类型、i18n 与 Markdown 渲染 |
| `scripts/` | 开发、构建与 i18n / 工作流校验脚本 |
| `docs/` | 使用、部署、运维、开发与文档索引 |
| `dist/web`、`dist/public`、`target/` | 构建产物，不提交 |

## 6. 实现要点

| 主题 | 位置与要点 |
| --- | --- |
| 网络代理 | `server/net_proxy.rs`：`proxyMode`（`system` / `direct` / `proxy`）决定出站，`ResolvedProxy::from_mode` + `apply_proxy` 供启动、保存与检测复用；`POST /api/admin/network/proxy-check` 用草稿参数访问固定 IP 回显服务，只返回公网出口 IP、来源、耗时、错误与内置归属地结果，不探测业务站点；回环 / 内网 / Docker 始终直连 |
| 规则中心 | `server/rule_center.rs` + `server/rule_center_keywords.json`：INI 解析与动态渲染、校验、Clash 预览与路由测试、CRUD / 发布、预设规则恢复、统一检验引擎；规则持久化在 `dynamicRules`，默认规则 `subgate-default`（「基于 CM_Online_Full_CF 动态增强规则」）可编辑可删除，`restore_preset_rule` 负责重建 / 重置并重新加入规则配置；静态分组删除由 `src/web/ruleGroups.ts` 清理目标 / 成员 / raw，动态移除策略组由 `RulePostprocessProfile.removed_groups` 在 Clash / Mihomo 输出阶段处理；发布规则走 `/__sg/rules/<id>.ini`（ETag + 304），名称上限 200 |
| 公告与 Markdown | `server/models.rs` 的 `announcements` 校验、生效过滤与内容指纹；`AnnouncementsView.vue` 负责 CRUD / 时间窗 / 预览；`MarkdownEditor.vue` 封装 md-editor-v3；`MarkdownView.vue` 与 `src/shared/markdown.ts` 用 markdown-it 安全渲染；`DateTimePicker.vue` 用 Reka UI |
| 公告加载与分包 | 公开页仅在确有公告时动态加载 Markdown 渲染器；后台编辑器在打开公告弹窗时异步加载；`vite.config.ts` / `vite.public.config.ts` 将 Markdown / 编辑器 / Reka 从首屏 vendor 拆出，并用空实现替换 `@codemirror/language-data` |
| 规则前端 | `RuleManagerView.vue`（规则内容 / 动态能力 / 校验 / 预览 / 单条检验）、`RulePolicyEditor.vue`；报告组件 `rule-inspect/RuleInspectReport.vue`、`RuleInspectReportDialog.vue`、`rule-inspect.css`，后台与公开页共用；移动端报告弹窗为带 12px 边距的近满屏弹窗 |
| 地区策略 | `server/regions.json` + `regions.rs`（ISO 3166-1 250 条词表）、`region_policy.rs`（地区组重建、选择器策略、幂等）、`node_geo.rs`（DNS 与归属地补位、2 秒预算）；诊断仅保存在内存队列（≤24 条） |
| 节点脱敏 | `node_mask.rs`：请求级假订阅统一前缀 `sgmask-`、回调凭证 128 位 / 120 秒 TTL / 最多 256 条或 32 MiB；仅支持 `/sub` 与 `/d/<code>`；残留假值返回 502 失败关闭；`/__sg/f/<token>` 无需登录、不写日志、不进黑名单与限流 |
| 默认命名 | `naming.rs`：品牌 + 日期时间的默认订阅名（模板 `{brand}`/`{date}`/`{time}`，`Asia/Shanghai` 实时生成）、文件名清洗与 `content-disposition` 编码，公开页、`/sub` 与聚合共用 |
| 聚合订阅 | `aggregation.rs`：订阅源抓取与解析、聚合分组生成、`/agg/<token>` 只读输出；默认刷新 360 分钟、最小 1 分钟 |
| 性能 | `regions.rs` 用 `OnceLock` 预建词表索引；`cache.rs` 用 `BTreeMap` 维护淘汰顺序；SQLite 启动时创建 `idx_logs_subscription_ts` 部分索引；英文词条按需加载；Markdown 渲染与摘要带缓存，依赖按需拆包 |
| 托管转换器 | `converters.rs`：Docker Engine API、蓝绿更新与回滚、自动更新、容器配置（网络 / 挂载 / 端口 / DNS / Hosts / 环境变量 / 重启策略） |

## 7. 改动落点

| 想做的事 | 落点 |
| --- | --- |
| 后端核心 / 管理 API | `server/app.rs`、`server/admin.rs` 等模块与对应测试 |
| 管理后台页面 | `src/web/components/**`、`src/web/App.vue`、`src/web/style.css` |
| 共享类型 | `src/shared/types.ts` 与后端序列化模型同步改 |
| 版本号与版本展示 | `build.rs` 与版本链路文件，并更新测试 |
| 环境变量 / 配置 / API / 数据库 | 同步更新 `README.md`、`README_EN.md`、`docs/GUIDE.md`、`.env.example` |
| 公告 / Markdown / 时间选择 | `server/models.rs`、`AnnouncementsView.vue`、`MarkdownEditor.vue`、`MarkdownView.vue`、`src/shared/markdown.ts`、`DateTimePicker.vue` |
| Docker / 发布 / 版本规则 | 同步更新 `README.md`、`README_EN.md`、`docs/DEPLOY.md`、`docs/operations.md`、`docs/GUIDE.md` |
| GitHub Actions | 先读 `AGENTS.md` 与 `docs/operations.md`，跑 `bun run check:workflows` |

## 8. 分支、提交与发布

- 长期分支只有 `main` 与 `dev`：所有改动在 `dev` 进行，`main` 仅通过 PR 合入，合并后自动同步回 `dev`。
- 开始前先同步 `dev` 最新内容，不依赖旧对话里的文件内容或 SHA。
- 提交信息用中文 Conventional Commits：`type(scope): 中文描述`；一次提交聚焦一个变更，改行为同步改文档并放在同一提交。涉及破坏性变更时在正文补充 `BREAKING CHANGE:`。
- `main-inclusion.yml` 要求 PR 分支包含最新 `main`（兼容 Squash Merge）。
- 发布版本由工作流按 `Asia/Shanghai` 当天日期计算（`YYYY.MM.DD`，同日递增 `.N`），通过 `APP_VERSION` / `APP_COMMIT` / `APP_BRANCH` 注入镜像；`package.json` 不声明 `version`。
- 本地构建优先级：`APP_VERSION` → 根目录 `VERSION` → 精确匹配当前提交的日期 tag → 当天 `+dev`；提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，缺失为 `unknown`。

完整规则见 [AGENTS.md](../AGENTS.md) 与 [CONTRIBUTING.md](../CONTRIBUTING.md)；发布与工作流见 [operations.md](operations.md)。
