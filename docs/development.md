# 开发

从零到能改代码的入口。**动手前必读 [AGENTS.md](../AGENTS.md)（硬规则）；修改 GitHub Actions 前还必须阅读 [operations.md](operations.md)。**

---

## 1. 环境

| 需要 | 版本 | 用途 |
| --- | --- | --- |
| Bun | **≥1.3.14** | 安装依赖、构建前端、运行开发与工具脚本 |
| Rust | **stable（edition 2024）** | 构建并测试后端；`rust-embed` 将 `dist/web` 与 `dist/public` 编译进单个二进制 |
| Docker | 可选 | 验证镜像与内置转换器托管行为 |

```bash
git clone git@github.com:geekMus/subgate.git
cd subgate
bun install --frozen-lockfile
bun run dev
```

`bun run dev` 同时启动管理后台 Vite（`0.0.0.0:27102`，`strictPort`）、公开页 Vite（`0.0.0.0:27103`，`strictPort`）与 Rust 后端（自动构建并守护 `target/debug/subgate`），默认设置 `DEV_FRONTEND_URL=http://127.0.0.1:27102` 与 `DEV_PUBLIC_URL=http://127.0.0.1:27103`；未显式设置时同时把 `ADMIN_HOST` 设为 `0.0.0.0`，公开页（`0.0.0.0:27100`）与管理后台（`0.0.0.0:27101`）默认对局域网开放。访问管理端口时，`/admin` 重定向会跟随请求 Host 改写 Vite 地址，因此本机与局域网设备都能跳转到同一主机上的 `27102` 端口；公开端口的 `/` 与 `/ui/*` 由后端反向代理到 `27103` 公开页 Vite，页面来源保持 `27100` 不变（生成的订阅链接仍是公网端口），HMR WebSocket 直接连接 `27103`；开发模式直接访问公开页 Vite（`27103`）时也会校验后端「公开页」开关，关闭后页面请求同样返回 404。因此修改 `src/web/**` 或 `src/public/**` 后对应页面会实时热更新；修改 `server/**`、`build.rs`、`Cargo.toml` 或 `Cargo.lock` 后会自动重新 `cargo build` 并重启后端，均无需重新构建或手动重启开发进程。显式将 `DEV_FRONTEND_URL` 或 `DEV_PUBLIC_URL` 设为空时，对应页面改用内嵌 `dist/web` / `dist/public`（不热更新）。开发模式默认管理密码为 `pw`：在共享局域网使用前请设置 `ADMIN_PASSWORD`，或设置 `ADMIN_HOST=127.0.0.1` 仅保留本机回环访问。

| 服务 | 地址 | 说明 |
| --- | --- | --- |
| 公网转换入口 | `http://127.0.0.1:27100`（局域网：`http://<本机局域网 IP>:27100`） | 公开页（开发模式反向代理到公开页 Vite 热更新；关闭 `DEV_PUBLIC_URL` 时使用嵌入 `dist/public`）、`/d/<code>` 短链、公开辅助接口、兼容公开接口、`/version` 与 `/healthz` |
| 管理后台 / API | `http://127.0.0.1:27101/admin/`（局域网：`http://<本机局域网 IP>:27101/admin/`） | 开发模式 302 跳转到 Vite（跟随访问 Host） |
| Vite 开发服务器 | `http://127.0.0.1:27102`（监听 `0.0.0.0`） | 管理后台热更新，`bun run dev:web` 单独启动；局域网可用 `http://<本机局域网 IP>:27102` |
| 公开页 Vite 开发服务器 | `http://127.0.0.1:27103`（监听 `0.0.0.0`） | 公开页热更新（页面入口 `/ui/`），`bun run dev:public` 单独启动，代理 `/sub`、`/d`、`/api/public` 到 `27100`；`bun run dev` 默认通过 `27100` 反向代理页面并直连 `27103` 的 HMR |

也可分终端运行 `bun run dev:web` / `bun run dev:public` / `bun run dev:server`；参考 [.env.example](../.env.example) 配置本地环境。开发模式（debug）未设置 `ADMIN_PASSWORD` 时默认密码为 `pw`；release / Docker 未设置时默认使用固定初始密码 `password`，启动日志与后台会提醒修改，首次登录后请在「安全与维护 → 管理密码」修改（数据库加盐哈希优先）。

Vite 代理约定：管理后台的 `/api` 与 `/metrics` 代理到管理端口 `27101`；管理后台与公开页的 `/sub`、`/version`、`/convert`、`/getprofile` 等兼容公开路径以及公开页的 `/d`、`/api/public` 代理到公网端口 `27100`。显式将 `DEV_FRONTEND_URL` 设为空时使用内嵌 `dist/web`。

---

## 2. 命令

| 命令 | 作用 |
| --- | --- |
| `bun run dev` | 同时启动 Vite 与 Rust 后端（前端热更新，后端改动自动重建并重启） |
| `bun run dev:web` / `bun run dev:public` / `bun run dev:server` | 单独启动管理后台 Vite / 公开页 Vite / Rust 后端 |
| `bun run build:web` | 构建管理后台到 `dist/web`，并构建公开页到 `dist/public` |
| `bun run build:server` / `bun run build` | `cargo build --release` / 前端构建后构建后端 |
| `bun run typecheck` | `vue-tsc -p tsconfig.web.json --noEmit` |
| `bun run check:workflows` | 校验 GitHub Actions 工作流规则与 action 版本 |
| `bun run check:i18n` | 校验前端 / 后端国际化词库覆盖、占位符一致性与源码残留中文 |
| `bun run check:rust` | `cargo clippy --all-targets -- -D warnings` |
| `bun run check` | 国际化校验 + 工作流校验 + Vue 类型检查 + 前端构建（不运行 Rust 检查与测试） |
| `bun run test` | `cargo test`（后端单元 / 集成测试） |

生产构建后的手动启动：导出所需环境变量后运行 `./target/release/subgate`（二进制不读取 `.env` 文件，`.env` 仅由 Compose 等工具加载）。

**构建前置**：`rust-embed` 在编译期嵌入 `dist/web` 与 `dist/public`，干净检出后先执行 `bun run build:web`（或 `bun run check`）再执行 `cargo test` / `cargo build --release`。直接运行 release 二进制且未设置 `DEV_FRONTEND_URL` 时使用内嵌管理台与公开页，不热更新。

---

## 3. 提交前必须过闸门

```bash
bun run check
bun run check:rust
bun run test
```

按改动类型追加：修改 `.github/workflows/**` 或校验脚本时运行 `bun run check:workflows`；只改前端可单独运行 `bun run typecheck` / `bun run build:web`；只改后端可在已有 `dist/web` 与 `dist/public` 时单独运行 `bun run check:rust` / `cargo test`。

- `bun run check` 执行国际化词库校验、工作流校验、`vue-tsc` 类型检查与 `vite build`（后台与公开页），不运行单元测试。
- `bun run check:rust` 需先有 `dist/web` 与 `dist/public`，确保后端与测试代码零 Clippy 告警。
- `bun run test` 当前仅为 `cargo test`；项目尚未配置前端单元测试框架与覆盖率阈值，如需引入请先与维护者确认并同步 `package.json`、文档与 CI。
- CI 中 `quality-checks.yml` 在推送 `dev` 与面向 `main` / `dev` 的 PR 时运行 `bun run check` 及 Rust 静态检查 / 单元测试，由 `质量检查门槛` 汇总。`publish-image.yml` 在 `main` 上先运行 `bun run check` 与 `bun run test` 再构建镜像。本地与 CI 都不会自动验证远端 Actions 运行结果，需在 Actions 页面确认。

---

### 国际化（i18n）约定

- 支持中文（默认）与英文；用户语言保存在 `localStorage` 的 `sg_locale`，后台与公开页顶栏（登录页右上角）提供切换入口，`html lang`、标题与 Element Plus 语言同步更新。
- 前端统一通过 `@shared/i18n` 的 `t("中文源文案", params)` 取文案：中文即源码键，英文词典位于 `src/shared/i18n.en.ts`、`src/web/i18n/parts/*.ts`（后台）与 `src/public/i18n/messages.ts`（公开页）。
- 后端面向界面的错误与提示通过 `Accept-Language`（含 `en` 返回英文，缺省或 `zh` 返回中文）本地化，词库位于 `server/i18n_messages.json`，由 `server/i18n.rs` 的请求中间件统一处理 JSON 消息字段。
- 新增或修改文案后运行 `bun run check:i18n`；`bun run check` 已包含该步骤。

### 移动端输入法与自动聚焦约定（强制）

- 任何非文本输入交互都不得自动弹出移动端软键盘：打开弹窗 / 抽屉 / 菜单 / 折叠区 / 标签页、点击按钮 / 开关 / 选择器 / 筛选 / 标签等，只能聚焦容器或按钮，不得把焦点交给可编辑 `input` / `textarea`。仅用户明确点击可编辑输入框（或在可筛选选择器选项已展开后再次点击其输入框）才允许聚焦。
- 不要在弹窗打开、表单校验失败或定位错误时调用 `focus()`，也不要给输入框添加 `autofocus`；校验失败只滚动到错误位置。复制回退所需的只读隐藏文本域与语言按钮回焦不受此限制。
- Element Plus 选择器统一由 `src/web/touchInputGuard.ts` 处理（`installTouchInputGuard()` 已在 `src/web/main.ts` 与 `src/public/main.ts` 安装）：触屏（touch / pen 指针）首次点击 `.el-select` 或只读输入框只展开选项不聚焦；可筛选 / 允许创建输入框仅在菜单已展开后再次点击输入区域才允许聚焦；点击下拉选项或清除按钮后若 Element Plus 调用 `focus()` 会立即失焦；绑定到选择器输入框的 `label[for]` 点击被阻止聚焦。新增自定义下拉 / 弹层时需保持同样行为或复用该守卫。
- 验收方式：使用手机视口（≤639px）与触屏模拟打开各页面弹窗、选择器、筛选、折叠区与按钮，检查 `document.activeElement` 不为可编辑 `input` / `textarea`（显式输入测试除外），并检查下拉可选、清除、搜索及表单输入仍正常。

### 模糊测试（fuzz）

- 项目当前为单二进制 crate，尚未接入依赖 nightly 的 `cargo-fuzz`；核心解析与安全校验入口通过 `server/fuzz_tests.rs` 提供零依赖的确定性变异模糊测试，随 `cargo test`（也可用 `cargo test fuzz_` 单独运行）执行。
- 当前覆盖安全出站 URL / 转发目标校验、`parse_subscription_request`、订阅响应识别与节点计数、节点订阅解析以及黑名单规则校验；每个目标使用固定种子执行 1200 轮字节级变异，验证不会 panic 且保持基本不变量。
- 后续若引入 `cargo-fuzz`，建议先把解析器拆分为 library target 并补充真实订阅 / 规则语料；修改相关解析器或 URL 校验时，应同步扩充种子或变异策略。

---

## 4. 目录与边界

```text
server/          Rust 后端（Axum、SQLite、上游代理、管理 API、版本与静态资源嵌入）
src/web/         Vue 3 管理后台与页面（含 src/web/assets/brand-mark.svg 默认品牌图标）
src/public/      Vue 3 公开页（独立轻量入口，构建到 dist/public，通过 /ui/ 提供资源）
src/shared/      前后端共享类型
scripts/         开发启动脚本（dev.ts / dev-server.ts）、工作流校验（check-workflows.ts）与国际化校验（check-i18n.ts）
docs/            使用、部署、开发与运维文档（索引见 docs/README.md）
.github/         GitHub Actions 工作流、Issue / PR 模板与 Release 分类配置
build.rs         注入版本号、提交号、分支、构建时间与发布标记
Dockerfile / docker-compose*.yml  linux/arm64 镜像构建与双端口部署配置
```

| 范围 | 路径 | 约定 |
| --- | --- | --- |
| 后端 | `server/` | 单元测试以内联 `#[cfg(test)]` 为主；新增集成测试放 `server/tests/`；安全出站策略见 `server/net_guard.rs`，后端适配器契约见 `server/backend_adapter.rs`，模糊测试见 `server/fuzz_tests.rs` |
| 前端 | `src/web/`、`src/public/` | 当前未配置独立单元测试框架；公开页样式独立于后台，按需引入 Element Plus 组件并自定义主题样式 |
| 共享类型 | `src/shared/types.ts` | 与后端返回模型同步修改 |
| 版本链路 | `build.rs` → `server/app.rs` / `server/admin.rs` → `src/web/project.ts` / `App.vue` / `LoginView.vue` | 修改时保持一致并更新相关测试 |
| 构建产物 | `dist/web`、`dist/public`、`target/` | `dist/web` 与 `dist/public` 是编译 Rust 的必需前置，由 `bun run build:web` 生成；不提交构建产物 |
| 配置与文档 | `.env.example`、`docker-compose*.yml`、`Dockerfile`、`AGENTS.md`、`docs/`、`.github/workflows/` | 修改环境变量、配置、API、数据库结构、Docker 或工作流时同步更新文档 |

不要将密码、Token、Cookie、真实订阅链接、生产数据或个人信息写入代码、测试快照、日志或提交记录。

### 节点脱敏原理（开发者说明）

节点脱敏用于隔离“真实节点”和“转换后端”。该原理与限制只在文档中维护，后台界面不提供原理演示或说明弹窗。

1. **网关拉取真实订阅**：开启脱敏并填写后端可访问的公开基础地址后，`/sub` 与 `/d/<code>` 的缓存未命中请求由网关代拉真实订阅并解析节点。
2. **内存中生成假订阅**：网关把服务器、端口、凭据、SNI/Host、WS path、gRPC serviceName、REALITY 参数、SS 插件选项等敏感字段替换为形态合法的假值，原始映射仅暂存在内存 `MaskStore`（随机 128 位回调凭证、120 秒 TTL，默认最多同时 256 条 / 32 MiB）。所有来源统一输出仅含 `proxies:` 的 Clash YAML（链接输入先映射为 Clash 节点，VMess 查询/片段后缀不透传敏感值），节点名保留但会清洗其中出现的真实敏感子串（主机、路径、端口与凭据）。所有文本型假值统一使用 `sgmask-<随机前缀>-` 前缀（如 `sgmask-<nonce>-h1.invalid`、`sgmask-<nonce>-s1`、`/sgmask-<nonce>-p1`），假 UUID 使用 `sgmask` 的十六进制前缀 `73676d61-736b` 以保持形态合法；统一前缀便于在响应或后端日志中快速检索定位脱敏数据。
3. **后端只接触假数据**：网关把 `url` 重写为 `/__sg/f/<token>` 回调地址后交给后端，转发前剥离 `Referer`；后端只看到假节点与假回调地址。反向代理需放行回调路径、关闭缓存与 WAF/验证码拦截。
4. **返回后本地还原**：后端转换结果回到网关后，按 Clash YAML / JSON / Surge·QuanX INI / Base64 链接等格式还原真实值，并修复模板与 `MANAGED-CONFIG` 中回显的假 URL；若仍残留假值则返回 502 失败关闭，不会降级使用真实订阅；错误信息会包含残留假值标记及所在行 / 列位置，便于快速定位到后端输出中的对应位置。
5. **用完即清**：请求结束后立即销毁假订阅、回调凭证与映射，不落库；后台「节点脱敏」页仅保留最近 200 条内存任务记录，用于观察阶段与 Git 风格安全对比（明细只含假占位符、类别、首字符提示、长度、出现次数与还原次数，不包含真实值）。

限制与边界：

- 仅支持 `/sub` 与 `/d/<code>`；`/sub2clashr`、`/surge2clash`、`/convert` 以及 `upload`、`filter_script`、`sort_script` 在脱敏模式下会被拒绝。
- 不隐藏节点数量、协议分布、节点名（除敏感子串外）、客户端 IP 与 UA；请求日志保存订阅链接、域名、订阅 ID，以及解析后的节点数量与流量 / 到期信息（`Subscription-UserInfo`），不保存节点内容、完整响应原文或订阅快照；后端自身日志 / 缓存 / 反向代理日志只能留下失效的假数据。
- `/__sg/f/<token>` 仅支持 GET/HEAD、`Cache-Control: no-store`、无需登录、不写请求日志，也不进入黑名单/限流；token 无效、已销毁或过期返回 404。
- 实现位于 `server/node_mask.rs`，受保护转发与还原入口位于 `server/proxy.rs`，管理界面位于 `src/web/components/NodeMaskView.vue` 与 `NodeMaskDetailPanel.vue`。

### 内置规则与地区识别（开发者说明）

- 规则资产与注册表：`server/builtin_rules.rs` 与 `server/builtin_rules/online_full_cf.ini`（内嵌静态基座，记录上游来源与同步日期）作为默认规则与旧版兼容路由的静态来源；公开路由 `/__sg/rules/<id>.ini` 同时提供规则渲染与旧内置静态路由（ETag 取资产 / 内容哈希）。请求中的旧内置规则地址由网关识别并在转发前替换为可拉取的基座地址（`auto` / `self_hosted` / `mirror`）。
- 统一词表：`server/regions.json` + `server/regions.rs`，覆盖 ISO 3166-1（250 条目，中英文名、国旗、强/弱别名与优先级），转换链路地区策略与订阅聚合分组共用分类器；维护词表时需保持 `cargo test regions::` 通过。
- 动态地区策略：`server/region_policy.rs` 读取 `server/region_policy.json`（地区组默认测速模板、选择器模式 all / regions / append / keep / none、preferred 偏好地区、分组命名格式与 tail_markers），按节点名称与可选归属地决策重建地区组、裁剪无节点地区组及其引用、生成兜底组和选择器成员；`server/node_geo.rs` 负责节点服务器 DNS 解析、复用 `geo.rs` 归属地解析与缓存、CDN/Anycast 低置信度判定与 2 秒请求级预算。运行时设置 `RuntimeSettings.rule_postprocess` 保存可版本化的 `RulePostprocessProfile`（规则基座来源与自定义上游地址、命名格式、兜底开关与名称、空组裁剪、测速模板、选择器策略、自定义别名与追加规则），写入前由 `normalize_rule_postprocess` 校验并归一化；`GET /api/admin/rule-postprocess/defaults` 返回内置默认方案。`server/proxy.rs` 在响应进入内存缓存前据此执行后处理，并将策略指纹与方案 SHA-256 加入缓存键；诊断仅保存在 `AppState` 内存队列（最多 24 条，不含节点名称或地址）。
- 旧版全局规则后处理页面已从界面移除（不再提供「内置规则与全局策略」副视图或内置 / 外置规则分类）；旧后端配置 API 与方案分享格式保留兼容（`src/shared/rulePostprocess.ts`，`format: "subgate.rule-postprocess"`、`version: 1`、`exportedAt`、`profile`、`options`，`options` 仅含节点归属地补位、冲突策略与地区优先级，不含实例私有配置），新的规则以自身独立 `profile` 在规则编辑页「动态能力」中维护。
- 规则管理 / 规则检验：`server/rule_center.rs`（能力与地区关键词在 `server/rule_center_keywords.json`）实现 ACL4SSR / subconverter INI 解析与动态渲染、结构化校验、Clash / FlClash 预览与路由测试、规则 CRUD / 发布 / 规则配置同步，以及统一规则检验引擎（能力画像证据、中国大陆分流模式、地区分流、目标角色与流量统计）。`MAX_RULE_NAME_CHARS = 200` 与 `MAX_REMOTE_CONFIG_LABEL_CHARS = 200` 统一规则名称与规则配置名称上限；`default_dynamic_rule()` / `default_dynamic_rules()` 预置默认规则 `subgate-default`（名称「Subgate 通用规则」，已发布，来源类型 `default`），`RuntimeSettings.dynamic_rules`（settings `dynamicRules`）持久化全部规则，每条规则保存来源 `source`、静态 `spec`、独立 `profile` 与发布状态；默认规则可编辑、可删除且删除后不会重建。发布 / 默认规则由公开只读路由 `/__sg/rules/<id>.ini` 按需动态渲染（ETag + 304），`server/proxy.rs` 识别规则地址后重写上游 `config` 为可拉取地址、按规则自身 `profile` 执行动态地区策略并纳入缓存指纹；`RemoteConfigItem.dynamic_rule_id`（`dynamicRuleId`）关联规则配置项并校验规则已发布，公开 `/api/public/config` 对应 option 带 `dynamic: true`。
- 规则检验来源：`GET /api/admin/rules/inspect/sources`（`collect_inspect_targets`）统一列出规则库全部规则（含默认规则与草稿）以及规则配置中的静态规则 URL；`POST /api/admin/rules/inspect` 接受 `{ruleId}`、`{url, name?}`（服务端经安全出站拉取，单次超时 8 秒、失败自动重试 1 次、2 MB 上限；在后台选择系统代理或代理后由动态代理客户端统一转发，代理解析目标域名）或 `{content, name?}`，不再有内部 / 外部模式切换。公开页对应接口为 `GET /api/public/rules/inspect/sources`（`collect_public_inspect_targets`，仅公开服务配置中已发布规则与静态规则 URL）与 `POST /api/public/rules/inspect`（规则库引用仅允许规则配置中已发布规则，外部 URL / 内容复用 `inspect_external_request`）；路由注册在公开路由器并由 `public_service_disabled` 按 `public_page_enabled` 统一门控。
- 网络设置：`server/net_proxy.rs` 负责出口模式（`system` / `direct` / `proxy`，settings 键 `proxyMode`）、代理地址与绕过列表校验（支持 http / https / socks5 / socks5h，以及域名 / 子域、IP、CIDR 绕过项，自动绕过回环、私有网段、单标签 / 本地主机名与 Docker 内部主机）、`ResolvedProxy` 代理构造（系统代理交给 reqwest 读取 `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` / `NO_PROXY`；直连显式 `no_proxy()`；自定义代理使用固定地址与绕过规则并替换环境变量）、`DynamicClient` 动态客户端与 `build_http_client`；`RuntimeSettings` 使用 `proxyMode` / `proxyUrl` / `proxyBypass`（settings 表分键持久化，缺少 `proxyMode` 的旧库按 `proxyEnabled` true→proxy、false→direct 自动迁移，配置导出未包含敏感信息时去除代理凭据）；`AppState::set_settings` 在出口模式或代理字段变化时原地替换 `state.http` 与 `OutboundClient` 的代理客户端并立即生效，规则来源、订阅源 / 聚合、节点脱敏、告警 Webhook、Geo 在线查询、版本检查、后端探测 / 转发与托管转换器镜像摘要查询统一经动态客户端出站；Docker Engine API、托管容器健康检查与直接连接客户端保持直连；后台 `src/web/components/NetworkView.vue` 用分段控件呈现「系统代理 / 直连 / 代理」三种出口方式，代理地址与绕过列表以高度 + 透明度过渡展开（0.38s，遵循 `prefers-reduced-motion`），折叠时不占位，其余说明固定高度以避免页面跳动。
- 网络代理检测：`POST /api/admin/network/proxy-check`（`admin::proxy_check`）用草稿的 `proxyMode` / `proxyUrl` / `proxyBypass` 构建客户端（`ResolvedProxy::from_mode` + `apply_proxy`），最多并发探测 3 个目标（默认 `https://www.baidu.com/`、`https://www.gstatic.com/generate_204`、`https://www.cloudflare.com/cdn-cgi/trace`），返回每个目标的成功状态、HTTP 状态码、耗时、错误原因与 Cloudflare trace 中的出口 IP（`elapsedMs` / `egressIp`），同时返回进程可见的系统代理环境变量（`system_proxy_env()`，大小写两种拼写都识别、凭据已脱敏）；自定义目标仅接受 http / https 且不能包含认证信息，超过 3 个直接 400；结果不写入数据库，仅记录一条 `settings.proxy_check` 审计。
- 前端规则页面：`src/web/components/RuleManagerView.vue`（规则库、规则配置来源与外部地址解析、内容 / 动态能力 / 校验 / 预览四标签编辑、发布与规则配置弹窗）、`RulePolicyEditor.vue`（可复用的动态策略编辑组件）与 `RuleInspectView.vue`（后台壳层）；规则检验工作台、报告与报告弹窗抽取到 `src/web/components/rule-inspect/RuleInspectWorkbench.vue`、`RuleInspectReport.vue`、`RuleInspectReportDialog.vue` 与 `rule-inspect.css`，后台与公开页 `src/public/RuleInspectSection.vue` 共用；公开页通过顶部「订阅转换 / 规则检验」功能切换异步加载，规则来源使用与转换表单一致、默认留空的可筛选 / 可输入分组下拉框（可选择已发布规则配置或直接输入规则地址），并支持上传规则文件后自动开始检验；检验报告在共享弹窗中展示（桌面居中，移动端为带边距的自适应弹窗，非全屏；头部与底部操作固定、内容区滚动）；样式变量兼容 `--st-*` 与 `--pub-*` 两套主题；共享英文词条位于 `src/shared/i18n-inspection.en.ts`；文案映射集中在 `src/web/ruleCenterUi.ts`。检验报告的所有结论由后端结构化数据在前端动态拼接，不写死文案；策略组地区识别使用 `server/regions.rs` 分类器，并在 `regions.json` 的 `non_region_group_hints` 中以 `=ai` 等精确词条排除非地区分组误判。
- 默认规则与迁移：`db.rs` 的 `migrate_default_dynamic_rule` 一次性预置默认规则并把旧 `builtinId` 规则配置项转换为 `dynamicRuleId=subgate-default`（保留原分组、名称、标签、默认标记和顺序）；迁移标记写入后即使用户删除默认规则并保存，重启也不会重新生成。`builtinId` 仅作旧配置兼容保留。
- 相关测试：`cargo test regions::`（词表与分类）、`rule_center::`（INI 解析 / 往返 / 校验 / 预览 / 路由测试、默认规则与统一检验目标、内外部规则内容分析、规则规范化）、`db::tests::migration_seeds_default_rule_and_converts_builtin_remote_config`（默认规则迁移与删除后不重建）、`region_policy::`（分组重写、选择器策略、幂等、冲突与优先级、后处理方案配置与归一化）、`node_geo::`（归属地补位与缓存）、`builtin_rules::` 以及 `app::tests` 中的 `default_rule_library_inspection_sources_and_deletion_flow`（默认规则预置 → 检验来源 → 默认 / URL 检验 → 删除清理）与 `public_rule_inspection_exposes_only_public_config_and_reports`（公开检验来源过滤、公开报告与门控）、`dynamic_rule_authoring_publish_public_route_and_conversion_flow`（解析 → 校验 → 预览 → 建草稿 → 发布并入规则配置 → 动态 INI / ETag → 转换重写与 profile 生效 → 更新缓存失效 → 规则配置增删与规则删除清理）与旧内置路由兼容测试；界面变更按项目约定进行桌面、平板、手机与亮暗主题浏览器验证。

---

### 性能与热路径约定（开发者说明）

- Clash 响应地区后处理通过 `parse_clash_document` 只解析一次 YAML，随后由 `collect_geo_candidates_from_document` 与 `process_clash_document` 共享同一文档 DOM（`process_clash_yaml` / `collect_geo_candidates` 仅作为测试包装保留），避免归属地补位开启时重复解析。
- `server/regions.rs` 使用 `OnceLock` 预构建 ISO / 国旗 / 别名词表索引，热路径不再为每个节点全表扫描或重复分配小写 token；`server/region_policy.rs` 的默认地区优先级排序结果同样静态缓存，自定义优先级才构建临时排名。
- 内存响应缓存 `server/cache.rs` 使用 `BTreeMap<(created_at, seq), key>` 维护淘汰顺序，满载时按创建时间 O(log n) 淘汰最旧条目，保持原有容量、替换与计数语义。
- SQLite 启动时自动创建 `idx_logs_subscription_ts` 部分索引（`response_kind = 'subscription'`），订阅统计与概览热点域名 / ID 聚合直接走该索引。
- 英文 JSON 本地化只在字段实际发生变化时重新序列化响应体；前端管理端与公开页的英文词条通过 `registerLocaleLoader` / `ensureLocaleMessages` 动态加载，中文首屏不下载英文词条 chunk；转换器任务轮询在页面不可见时暂停并在恢复可见时立即补拉。

## 5. 改哪里

| 想做的事 | 落点 |
| --- | --- |
| 后端核心 / 管理 API | `server/app.rs`、`server/admin.rs` 等模块与对应测试 |
| 管理后台页面 | `src/web/components/**`、`src/web/App.vue`、`src/web/style.css` |
| 前后端共享类型 | `src/shared/types.ts` 与后端序列化模型同步修改 |
| 版本号 / 版本信息展示 | `build.rs` 与版本链路相关文件，并更新测试 |
| 环境变量 / 配置 / API / 数据库结构 | 同步更新 `README.md`、`README_EN.md`、`docs/GUIDE.md`、`.env.example` 等 |
| Docker / 发布 / 版本规则 | 同步更新 `README.md`、`README_EN.md`、`docs/DEPLOY.md`、`docs/operations.md`、`docs/GUIDE.md` |
| GitHub Actions | 先读 [AGENTS.md](../AGENTS.md) 与 [operations.md](operations.md)，运行 `bun run check:workflows` |
| 界面 | 使用真实浏览器验证桌面（≥1024px）、平板（640–1023px）、手机（≤639px）、短视口、亮 / 暗主题与受影响弹窗，并报告未验证项 |

界面验收基线见 [AGENTS.md](../AGENTS.md)「界面迭代重点与验收基线」。

---

## 6. 提交与分支

| 分支 | 用途 |
| --- | --- |
| `main` | 受保护发布分支，只通过 Pull Request 合入；合并后自动同步回 `dev` 并触发镜像发布 |
| `dev` | 日常开发主线，所有代码、文档、配置与工作流改动都在 `dev` 进行 |

- 长期保留分支只有 `main` 与 `dev`；除非维护者明确要求，不创建、恢复或建议新增长期分支。
- 开始工作前先同步 `dev` 最新内容，不依赖旧对话中的文件内容或 SHA。
- 提交信息使用中文 Conventional Commits：`type(scope): 中文描述`（如 `fix(proxy): 修复上游超时切换逻辑`），一次提交聚焦一个完整变更；改行为同步改文档并放在同一提交；每次任务完成后直接提交（除非明确要求暂不提交）。
- `main-inclusion.yml` 检查 PR 分支是否包含最新 `main`（兼容 Squash Merge）；面向 `main` 的 PR 合并后由 `sync-main-to-dev.yml` 自动同步回 `dev`。

完整规则见 [AGENTS.md](../AGENTS.md) 与 [CONTRIBUTING.md](../CONTRIBUTING.md)。

---

## 7. 构建与发版

- 镜像发布版本由发布工作流按 `Asia/Shanghai` 当天日期自动计算（`YYYY.MM.DD` 或同日修订 `.N`），通过 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 传入 Docker 构建；`package.json` 不声明 `version`。
- 本地构建按 `build.rs` 优先级解析：`APP_VERSION` → 根目录 `VERSION` 文件 → 精确匹配当前提交的日期 git tag（如 `v2026.12.19`）→ 当前日期 `+dev`；提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，其次取 git，缺失时为 `unknown`。
- 发布校验、GHCR 版本标签比较与运维步骤见 [operations.md](operations.md)；生产部署见 [DEPLOY.md](DEPLOY.md)。

---

相关文档统一索引在 [docs/README.md](README.md)。
