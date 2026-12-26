# Subgate 使用与配置指南

面向部署与日常使用。开发环境见 [development.md](development.md)，生产部署见 [DEPLOY.md](DEPLOY.md)，发布与工作流见 [operations.md](operations.md)。

## 1. 运行模型

- **单进程、双端口**：一个 Rust 进程同时提供公网入口与管理入口；公网端口只暴露公开接口与公开页，管理端口只暴露后台、管理 API 与指标。
- **配置即数据**：运行设置保存在 SQLite 的 `settings` 表，后台保存后立即生效；环境变量只是首次启动的初始默认值。
- **静态资源内嵌**：管理后台 `dist/web` 与公开页 `dist/public` 在编译期嵌入二进制，部署时不需要额外的静态文件服务。
- **数据边界**：请求日志保存订阅链接、域名、订阅 ID 与流量 / 到期摘要，不保存节点内容、完整响应或响应快照。

## 2. 端口与端点

### 公网端口

`HOST:PORT`，默认 `0.0.0.0:27100`。

| 路径 | 方法 | 说明 |
| --- | --- | --- |
| `/sub` | GET / HEAD | 订阅转换入口，固定由本站网关转发 |
| `/convert`、`/getprofile`、`/getruleset`、`/render`、`/sub2clashr`、`/surge2clash`、`/qx-rewrite`、`/qx-script` | GET | subconverter 兼容路径 |
| `/version`、`/healthz` | GET | 本地生成的版本与健康检查 |
| `/d/<code>` | GET / HEAD | 本站短链（公开创建仅支持 `/sub?...`；管理端创建的短链同时支持 `/agg/<token>[?target=...]`） |
| `/agg/<token>` | GET / HEAD | 私有匿名聚合订阅（默认按 User-Agent 自动判断 Clash YAML / Sing-Box JSON / Base64；支持 `?target=` / `?format=clash\|singbox\|base64\|uri`、`?config=` 临时覆盖规则与 `?raw=1` 跳过默认规则；规则转换在后端服务内完成，不依赖 `PUBLIC_BASE_URL`，返回汇总流量、`Profile-Update-Interval` 与 `Vary: User-Agent`，并记录订阅日志） |
| `/__sg/rules/<id>.ini` | GET / HEAD | 已发布规则的动态渲染（ETag / 304） |
| `/__sg/f/<token>` | GET / HEAD | 节点脱敏回调（请求级假订阅，`no-store`） |
| `/`、`/ui/*` | GET | 公开页（可在后台关闭） |
| `/api/public/config`、`POST /api/public/short-links` | GET / POST | 公开页配置（品牌、规则配置、当前生效公告）与短链创建 |
| `/api/public/rules/inspect/sources`、`POST /api/public/rules/inspect` | GET / POST | 公开页规则检验 |

其余路径返回 404；`/admin`、`/api/admin/*`、`/metrics`、`/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 在公网端口一律 404 / 403。后台「公开服务配置」可分别关闭公开页、订阅转换接口、短链与聚合订阅，关闭后对应入口返回 404，数据保留。

### 管理端口

`ADMIN_HOST:ADMIN_PORT`，默认 `127.0.0.1:27101`：`/admin/` 控制台、`/api/admin/*`、`/metrics`。远程管理请使用 SSH 端口转发，不要把管理端口发布到公网。

## 3. 环境变量

数据库中的运行设置优先于环境变量；下表为初始默认值。网络代理（`proxyMode` / `proxyUrl` / `proxyBypass`）等设置只能通过后台修改。

### 基础

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `HOST` / `PORT` | `0.0.0.0` / `27100` | 公网监听地址与端口 |
| `ADMIN_HOST` / `ADMIN_PORT` | `127.0.0.1` / `27101` | 管理监听地址与端口（镜像内为 `0.0.0.0`，仅建议通过回环映射暴露） |
| `DATA_DIR` | `data` | 数据目录（镜像内为 `/data`） |
| `DB_PATH` | `<DATA_DIR>/subgate.db` | SQLite 路径，支持 `:memory:` |
| `ADMIN_PASSWORD` | 无 | 初始管理密码。未设置时 release / Docker 使用固定初始密码，开发模式为 `pw`；首次登录后请立即在「安全与维护 → 管理密码」修改。数据库中的密码哈希优先于该变量。 |
| `SESSION_TTL_HOURS` | `168` | 登录会话有效期 |
| `UPSTREAM_TIMEOUT_MS` | `25000` | 单次上游请求超时 |
| `CLEANUP_INTERVAL_SEC` | `3600` | 日志清理与配额巡检间隔 |
| `REDIRECT_ROOT_TO_ADMIN` | `true` | 管理端口根路径是否跳转到 `/admin/` |
| `SUBGATE_SECRET_KEY` | 无 | 加密后端 Token 与 TOTP 密钥；设置后不可更换，否则旧数据无法解密 |
| `TZ` | `Asia/Shanghai` | 镜像时区 |

### 防护、限流与日志

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `RATE_LIMIT_ENABLED` / `RATE_LIMIT_MAX` / `RATE_LIMIT_WINDOW_SEC` | `true` / `60` / `60` | 按 IP 的请求限流 |
| `AUTO_BAN_ENABLED` / `AUTO_BAN_THRESHOLD` / `AUTO_BAN_DURATION_MIN` | `false` / `120` / `60` | 自动封禁开关、阈值与时长 |
| `SUB_ID_RATE_LIMIT_ENABLED` / `SUB_ID_RATE_LIMIT_MAX` / `SUB_ID_RATE_LIMIT_WINDOW_SEC` | `false` / `120` / `60` | 按订阅 ID 的限流 |
| `LOG_RETENTION_DAYS` / `LOG_MAX_ROWS` | `30` / `200000` | 日志保留天数与行数上限 |

### 归属地、地区策略与内置规则

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `GEO_MODE` | `online` | `online` / `local` / `auto` / `off` |
| `GEO_LOCAL_DB_PATH` | 空 | 本地 MaxMind MMDB 路径 |
| `REGION_POLICY_GEO_FALLBACK` | `true` | 名称无法判断地区时用服务器 IP 归属地补位 |
| `REGION_POLICY_CONFLICT` | `name_first` | 名称与归属地冲突时 `name_first` / `geo_first` |
| `REGION_PRIORITY` | 空 | 动态地区组的 ISO2 优先级列表 |
| `BUILTIN_RULES_ENABLED` | `true` | 是否启用内置规则与网关后处理 |
| `BUILTIN_FETCH_MODE` | `auto` | 内置规则基座拉取方式：`auto` / `self_hosted` / `mirror` |

地区组与地区选择器只在 Clash 系输出上生效：`target=clash`、`clashr`、`mihomo`，以及 `target=auto` 由客户端 UA 解析后落到这些格式的请求（浏览器 UA 默认按 Clash 处理）；其它格式（Surge / sing-box 等）原样返回。识别到的地区组会按规则的选择器分配加入如 `🚀 节点选择` 的组，默认分配为「全部地区」时即自动追加，未命中的空组与悬空引用会被清理。

### 对外地址、告警、出站与转换器

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `PUBLIC_BASE_URL` | 空 | 对外展示/复制基址，仅用于拼接公开分享链接、二维码与一键导入（不影响后端规则转换与数据交互） |
| `VERSION_PROVIDER` | 空 | 页脚版权归属名称 |
| `NODE_MASK_ENABLED` / `NODE_MASK_PUBLIC_BASE_URL` | `false` / 空 | 节点脱敏开关与后端可达的回调基址 |
| `ALERT_WEBHOOK_URL` / `ALERT_COOLDOWN_SEC` | 无 / `300` | 告警 Webhook 与冷却时间 |
| `GITHUB_CLIENT_ID` / `GITHUB_REPOSITORY` | 空 | 仅在选择覆盖项目内置的 Star 验证 Client ID 与仓库时使用（详见 [STAR_GATE.md](./STAR_GATE.md)） |
| `SSRF_ALLOW_PRIVATE_NETWORKS` | `false` | 允许服务端抓取回环 / 私网地址（元数据与链路本地地址始终阻止） |
| `DOCKER_API_URL` / `DOCKER_HOST` | 空 | Docker 连接回退地址（已挂载本机 socket 时优先） |
| `DOCKER_NETWORK` | 空 | 托管容器网络回退值，留空自动识别 |
| `CONVERTER_AUTO_UPDATE_CHECK_SEC` | `60` | 托管转换器自动更新扫描间隔 |
| `DEV_FRONTEND_URL` / `DEV_PUBLIC_URL` | 空 | 开发模式热更新地址，生产留空使用内嵌资源 |

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即修改）。

## 4. 后端选择、重试与缓存

- **后端选择**：权重轮询、优先最快，或按订阅 ID / 订阅链接 / 客户端 IP 固定后端；可开启灰度试用，让新后端先接少量流量。
- **重试与熔断**：按错误类型决定是否切换后端，设置总等待上限；连续失败自动暂停接新请求并定时试探恢复，也可手动摘流。
- **健康探测**：后台可探测单个后端；权重建议页按延迟与失败率给出调整建议。
- **缓存**：只缓存成功转换结果且只在内存；可配置有效期、条数上限、单条大小与「全部后端失败时返回旧缓存」。相同并发请求自动合并，响应带 `x-subgate-cache` 与 `x-subgate-attempts`。
- **缓存键**：完整转换参数 + 规则后处理策略指纹；规则变更会自动失效对应缓存。

## 5. 后台页面

| 分组 | 页面 | 作用 |
| --- | --- | --- |
| 监控 | 运行概览 / 请求日志 | 请求趋势、成功率、缓存命中、后端池状态；多条件日志筛选、详情、趋势与快速拉黑 |
| 订阅 | 订阅统计 / 订阅源 / 聚合分组 | 按订阅汇总请求、节点、流量、到期与趋势；维护聚合源与私有聚合订阅 |
| 转换 | 后端池 / 托管转换器 / 规则管理 | 后端与权重、Docker 转换器生命周期、规则 CRUD 与发布、单条规则检验 |
| 安全 | 防护与日志 / 黑名单 / 节点脱敏 | 限流、自动封禁、可信代理、日志保留；六类黑名单；脱敏状态与任务明细 |
| 系统 | 网络设置 / 公开服务配置 / Star 验证 / 公告 / 短链管理 / 告警通知 / 安全与维护 | 出站代理、品牌与公开服务开关、GitHub Star 验证、公开页公告、短链、Webhook、密码 / TOTP / 导入导出 / 存储 / 版本 |

### 默认订阅命名

公开页转换结果与聚合订阅的名字统一由 `server/naming.rs` 生成：默认模板 `{brand}-{date}-{time}`（例如 `Subgate-2026.12.26-21.30.45`），支持 `{brand}`、`{date}`、`{time}` 三个占位符，日期时间按 `Asia/Shanghai` 在每次请求时实时计算。模板可在「公开服务配置 → 站点品牌 → 默认订阅命名」修改。

- 公开页「订阅命名」留空时，下载文件名与一键导入的配置名使用默认名；填写后以用户输入为准。
- 聚合分组优先使用可转 ASCII 的分组名，中文分组名等无法使用时回落到默认名。
- 品牌或模板含中文时会附加 RFC 5987 的 `filename*`，客户端仍能显示完整名称。

## 6. 公告与 Markdown

后台「系统 → 公告」维护公开页顶部通知，数据保存在设置 `announcements` 数组；保存时统一校验：

- **数量与长度**：最多 20 条；标题 ≤120 字符，正文 ≤4000 字符；标题不能含控制字符，正文只允许换行与制表符。
- **级别与排序**：`danger`（重要）、`warning`（提醒）、`info`（信息）、`success`（成功）；公开接口只下发启用且在时间窗内的公告，按 重要 → 提醒 → 信息 → 成功 排序，同级按开始时间与更新时间。
- **时间窗**：开始 / 结束时间可留空；结束必须晚于开始；不可关闭的公告必须设置结束时间。
- **Markdown**：支持标题、段落、换行、加粗 / 斜体 / 删除线、行内代码、代码块、引用、有序 / 无序列表、分隔线、链接、裸链接、图片与表格。原始 HTML 不解析；链接只允许 http(s)、mailto、站内根路径与锚点，统一带 `target="_blank"` 与 `rel="noopener noreferrer nofollow"`。
- **编辑器**：后台使用 md-editor-v3，提供工具栏、实时预览、目录与字数统计；手机 / 平板（≤639px 或粗指针）只保留预览与目录，避免点击工具栏时编辑器主动聚焦、弹出输入法。
- **时间选择**：使用 Reka UI 日历 + 小时 / 分钟选择器，弹层内没有可编辑输入框；在 Element Plus 弹窗内层级正常，选择时间不会关闭底层弹窗。
- **公开页**：同一时间最多展示 3 条，其余通过「展开其余 N 条公告」查看；可关闭公告按 `id` + 内容指纹 `revision` 记录在 `localStorage` 的 `sg_notice_dismissals`，标题、正文或级别变化后指纹改变，公告重新出现。
- **公开接口**：`GET /api/public/config` 的 `announcements` 字段包含 `id`、`title`、`content`、`level`、`dismissible`、`revision` 与 `endsAt`；管理端通过 `GET / PUT /api/admin/settings` 整体读写设置。

### GitHub Star

后台「系统 → 安全与维护 → GitHub Star」与侧栏底部「版本信息」弹窗提供基于 GitHub Device Flow 的 Star 验证（零 scope、无需 client secret 与回调地址）：

- **项目内置、部署者零配置**：仓库来自 Cargo `repository` 构建元数据，Client ID 来自 `server/star_gate.rs` 的 `PROJECT_CLIENT_ID`；如需自建分支覆盖，可通过环境变量 `GITHUB_CLIENT_ID` / `GITHUB_REPOSITORY` 或设置字段 `starGate.clientId` / `starGate.repo` 覆盖。
- **默认强制保留域名打码**：订阅统计、请求日志（含实时 SSE）、短链管理、聚合订阅源与 URL 黑名单（含配置导出）默认保留域名、对敏感路径与参数打码；关闭脱敏开关（`maskSubscriptionUrls = false`）**必须先完成 GitHub Star 验证**（未验证接口返回 `403`，取消/解除验证自动恢复打码）。数据库始终通过 `db.key` + AES-256-GCM 完整加密保存。
- **公开页页脚安全须知**：无论是否 Star，公开转换页底部页脚始终保留「安全与使用须知」常驻入口，点击弹出说明弹窗，告知用户订阅链接存在被记录或泄露的风险。
- **验证状态与异步复核**：验证结果与加密后的 GitHub 令牌持久化在 SQLite 的 `star_sessions` 表（密钥为同目录 `db.key`，损坏或不可读写时直接报错拒绝启动），进程重启、换浏览器或 Cookie 丢失后由数据库恢复；独立 Cookie `sg_star`（HttpOnly、SameSite=Strict，有效期一年）只作为索引。Star 状态每天在后台异步单飞复核一次，区分 `401` 与 `403`/`429` 限流。
- **管理接口**：`GET /api/admin/star/status`、`POST /api/admin/star/device/start`、`POST /api/admin/star/device/poll`、`POST /api/admin/star/refresh`、`POST /api/admin/star/reset`、`PUT /api/admin/subscription-url-mask`。
- 完整说明见 [STAR_GATE.md](./STAR_GATE.md)。

## 7. 规则中心与预设规则

- **持久化**：规则保存在 `dynamicRules`，每条包含来源、静态条目 / 策略组、动态后处理方案、状态与时间戳。
- **草稿与发布**：从规则配置或外部地址解析草稿，编辑后实时校验、预览 Clash / FlClash；发布后的规则由 `/__sg/rules/<id>.ini` 动态渲染（ETag / 304），可选择同时加入规则配置。
- **预设规则**：ID 固定为 `subgate-default`，名称为「基于 CM_Online_Full_CF 动态增强规则」，静态基座来自 CM_Online_Full_CF（ACL4SSR Online Full CF），由网关做动态增强；可编辑、发布、删除。
- **删除与恢复**：删除会同时移除关联规则配置项。规则库点击「恢复预设规则」：缺失时按模板重建并加入默认规则配置；存在时重置名称、描述、来源、条目、策略组与动态方案，并重新加入规则配置；保留原创建时间，写入 `rule.restore_preset` 审计。
- **迁移**：旧版本保存的「Subgate 通用规则」「CM 动态增强规则」名称与描述会一次性迁移为新名称，不覆盖用户自定义名称；规则数量达到上限（100 条）时恢复失败并提示。
- **规则编排**：静态分组删除与动态移除策略组的完整模型见 [RULE_ENGINE.md](RULE_ENGINE.md)。
- **规则检验**：在「规则管理」中对单条规则执行结构化检验；公开页可从公开规则配置、外部地址或上传本地文件（≤1 MB）开始，输出能力画像、中国大陆分流、地区分流、目标角色、策略组与逐条明细；报告组件由后台与公开页共用。
- **CM / ACL 预设规则导入**：项目不再随包内置第三方 CM / ACL 规则配置，默认只保留内置动态规则。需要时可导入主分支的静态规则包（「CM规则」7 项、「ACL规则」15 项）：
  1. 打开「系统 → 公开服务配置」；
  2. 点击「批量导入」→「从地址导入」，填写 `https://raw.githubusercontent.com/geekMus/subgate/main/docs/cm-acl-rule-configs.json`；
  3. 预览、勾选要导入的项、按需映射分组，导入后保存生效。
  也可以下载该文件后通过「上传 JSON 文件」或「粘贴 JSON 内容」导入；仅支持 Subgate 批量导出格式。
- **静态策略组删除**：在「规则内容 → 策略组」删除任意静态组时，会同步清理规则目标与其他选择器中的 `[]组名` 引用；引用规则可选择回退到原组首个可引用成员（默认）、改为 DIRECT 或一并删除（FINAL / MATCH 始终保留并回退）。删除结果直接写入规则草稿，保存 / 发布后对所有目标生效。
- **动态移除策略组**：「动态能力 → 移除策略组」支持每行一个名称或 `*` 通配符，在 Clash / Mihomo 输出时移除组定义、其他分组成员引用，并把引用该组的规则目标回退到组内首个成员；只影响输出，不修改静态规则内容。

## 8. 管理 API

认证：`POST /api/admin/login` 换取 HttpOnly `sg_session` Cookie，或直接使用 `Authorization: Bearer <管理密码>`。登录与 Bearer 失败共用每 IP 5 次/分钟限速；除登录、`me`、`healthz` 外均需认证。

| 分组 | 主要端点 |
| --- | --- |
| 认证与安全 | `login`、`logout`、`me`、`password`、`security/totp`（`/setup`、`/enable`、`/disable`） |
| 统计与日志 | `stats`、`events`（SSE）、`logs`、`logs/{id}`、`logs/storage`、`subscriptions`、`audit` |
| 存储 | `storage`、`storage/cleanup` |
| 黑名单 | `blacklist`、`blacklist/{id}` |
| 短链 | `short-links`、`short-links/{id}` |
| 设置 | `settings`（GET / PUT，含 `announcements`）、`network/proxy-check` |
| 后端与路由 | `backends`、`backends/{id}`、`backends/{id}/probe`、`backend/status`、`routing`、`backends/weight-suggestions` |
| 转换器 | `converters/catalog`、`converters/settings`、`converters/settings/test`、`converters/docker/networks`、`converters`、`converters/{id}` 及 `start` / `stop` / `restart` / `check-update` / `update` / `rollback` / `logs` / `bind-backend`、`converters/auto-update/run`、`converters/tasks` |
| 缓存 | `cache` |
| 规则 | `rules`、`rules/{id}`、`rules/{id}/publish`、`rules/{id}/public-config`、`rules/restore-preset`、`rules/sources`、`rules/parse`、`rules/validate`、`rules/preview`、`rule-postprocess/defaults` |
| 规则检验 | `rules/inspect`、`rules/inspect/sources` |
| 配置 | `config/export`、`config/import` |
| 告警 | `alerts/settings`、`alerts/test` |
| 聚合 | `aggregation/sources`、`aggregation/sources/refresh`、`aggregation/sources/reorder`、`aggregation/sources/{id}`、`aggregation/sources/{id}/nodes`、`aggregation/sources/{id}/refresh`、`aggregation/profiles`、`aggregation/profiles/preview`、`aggregation/profiles/reorder`、`aggregation/profiles/{id}`、`aggregation/profiles/{id}/nodes`、`aggregation/profiles/{id}/reset-token` |
| 其它 | `version/check`、`ip-geo`、`region-diagnostics`、`node-mask/status`、`node-mask/tasks/{id}` |

```bash
# 登录并保存 Cookie
curl -c cookie.txt -X POST http://127.0.0.1:27101/api/admin/login \
  -H 'Content-Type: application/json' -d '{"password":"<管理密码>"}'

# 读取设置（含 announcements / dynamicRules / remoteConfigs）
curl -b cookie.txt http://127.0.0.1:27101/api/admin/settings

# 用未保存的代理设置做连通性检测
curl -b cookie.txt -X POST http://127.0.0.1:27101/api/admin/network/proxy-check \
  -H 'Content-Type: application/json' \
  -d '{"proxyMode":"proxy","proxyUrl":"http://127.0.0.1:7890","proxyBypass":""}'
```

## 9. 指标与告警

`/metrics` 只在管理端口提供且需认证（Prometheus 抓取时带 Bearer）：

- `subgate_build_info`、`subgate_uptime_seconds`、`subgate_alert_configured`
- `subgate_requests_total`、`subgate_requests_allowed_total`、`subgate_requests_blocked_total`、`subgate_requests_ratelimited_total`、`subgate_requests_errors_total`、`subgate_failover_requests_total`
- `subgate_cache_hits_total`、`subgate_cache_misses_total`、`subgate_cache_coalesced_total`、`subgate_cache_stale_total`、`subgate_cache_enabled`、`subgate_cache_entries`
- `subgate_empty_nodes_retries_total`、`subgate_region_policy_applied_total`、`subgate_region_policy_errors_total`、`subgate_region_policy_groups_created_total`

告警事件：后端熔断、后端恢复、全池不可用。Webhook 为 JSON POST，包含事件类型、级别、摘要、时间与详情；可在「告警通知」页发送测试查看实际负载。

## 10. 数据、备份与迁移

数据全部在 `DB_PATH` 指向的 SQLite 文件：

| 表 | 内容 |
| --- | --- |
| `settings` | 所有运行设置（键值对，JSON 值；含 `announcements`、`dynamicRules`、`remoteConfigs` 等） |
| `request_logs` | 请求日志与订阅摘要 |
| `backends` | 后端池 |
| `blacklist` | 黑名单 |
| `short_links` | 短链 |
| `agg_sources` / `agg_profiles` | 订阅源与聚合分组 |
| `converter_instances` | 托管转换器实例与 Docker 配置 |
| `admin_audit` / `admin_remember_tokens` | 操作记录与保持登录令牌 |
| `ip_geo` | IP 归属地缓存 |

备份保留数据库文件即可；配置了 `SUBGATE_SECRET_KEY` 时必须同时保留同一密钥。

升级兼容：

- 旧 `proxyEnabled` 开关自动迁移为 `proxyMode`（true → `proxy`，false → `direct`）。
- 历史内置规则配置一次性转换为可编辑的「基于 CM_Online_Full_CF 动态增强规则」。
- 旧版预设名称 / 描述一次性迁移为新名称，不覆盖自定义名称。
- 公告保存在 `settings.announcements`，不需要数据库迁移。

## 11. 托管转换器（仅 Docker）

- 需要挂载 `docker.sock` 或通过 `docker-socket-proxy` 提供 Docker API；未连接时页面显示连接引导。
- 内置镜像 `asdlokj1qpi23/subconverter`（v0.9.9 系列），支持自定义标签与镜像前缀；其他来源的新安装会被拒绝。
- 实例名即容器名与托管后端名；更新采用蓝绿流程（重命名旧容器 → 建新容器 → 健康检查 → 切换后端与清缓存 → 删除旧容器），失败自动恢复旧容器，成功后保留上一版本镜像可回滚。
- 可配置网络、bind / 命名卷挂载、端口映射、DNS、Hosts、环境变量与重启策略；不提供 privileged、capabilities、device/GPU 与自定义 socket。
- 托管后端由实例管理，后端池中不能改地址 / Token 或直接删除；卸载实例不删除已拉取镜像。

## 12. 已知限制

- 镜像支持 `linux/amd64`、`linux/arm64`、`linux/386` 与 `linux/arm/v7`；32 位目标由 `Dockerfile.cross` 交叉编译为 musl 静态二进制，`linux/arm/v6` 等其他架构暂未提供。
- 托管转换器仅支持 Docker，不支持进程模式。
- 规则检验为静态分析：不发真实请求，规则集按引用名与目标分组分析，路由测试为本地模拟结果。
- 公开页只暴露已发布的规则与规则地址，草稿不可见。
- 短链不提供反向解析接口，避免泄露原始订阅链接。
- 「系统代理」指进程可见的环境变量代理，不读取 Windows 系统（注册表 / WinHTTP）代理设置。
- 公告最多 20 条、正文最多 4000 字符；移动端公告编辑器只保留预览 / 目录，格式化语法需直接输入 Markdown。
- 公告正文是安全 Markdown，不执行原始 HTML；不支持自定义脚本或复杂嵌入内容。
- 动态「移除策略组」只对 Clash / Mihomo 输出生效；Surge、Quantumult 等其他目标仍使用静态规则内容。
- 管理后台与公开页要求 Chrome / Edge 94+、Firefox 93+、Safari 15.4+。
