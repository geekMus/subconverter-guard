# 使用与配置指南

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时生效；首次登录后请立即修改）。

## 1. 端口与端点

- **公网端口**（默认 `0.0.0.0:27100`）：仅提供公开服务；`/admin`、`/api/admin/*`、`/metrics`、`/readconf` 等管理路径一律返回 404/403。
- **管理端口**（默认 `127.0.0.1:27101`）：提供 `/admin/` 控制台、`/api/admin/*` 与 `/metrics`。

| 公开路径 | 方法 | 说明 |
| --- | --- | --- |
| `/sub` | GET / HEAD | 订阅转换入口 |
| `/convert`、`/getprofile`、`/getruleset`、`/render`、`/sub2clashr`、`/surge2clash`、`/qx-rewrite`、`/qx-script` | GET | subconverter 兼容路径 |
| `/d/<code>` | GET / HEAD | 短链跳转（公开创建仅限 `/sub?...`，管理端同时支持 `/agg/<token>`） |
| `/agg/<token>` | GET / HEAD | 私有聚合订阅（按 UA 自动识别格式，支持 `?target=`、`?format=`、`?config=` 与 `?raw=1`） |
| `/__sg/rules/<id>.ini` | GET / HEAD | 已发布规则动态渲染（ETag / 304；仅在被公开配置或聚合分组引用时可访问） |
| `/__sg/f/<token>` | GET / HEAD | 节点脱敏请求级假订阅回调（`no-store`，不写日志） |
| `/`、`/ui/*` | GET | 公开转换页（后台可关闭） |
| `/api/public/config`、`/api/public/short-links` | GET / POST | 公开页配置与短链创建 |
| `/api/public/rules/inspect/sources`、`/api/public/rules/inspect` | GET / POST | 公开页规则检验（每分钟限流 20 次） |
| `/version`、`/healthz` | GET | 版本与健康检查 |

后台「公开服务配置」可独立开关公开页、转换接口、短链与聚合订阅，关闭后对应入口返回 404，数据保留。

## 2. 环境变量

后台保存的 SQLite 设置优先于环境变量；以下均为首次启动默认值（网络代理等仅在后台配置）。

| 分组 | 变量 | 默认值 | 说明 |
| --- | --- | --- | --- |
| 基础 | `HOST` / `PORT` | `0.0.0.0` / `27100` | 公网监听地址与端口 |
| | `ADMIN_HOST` / `ADMIN_PORT` | `127.0.0.1` / `27101` | 管理监听地址与端口（镜像内 `0.0.0.0`，建议回环映射） |
| | `DATA_DIR` / `DB_PATH` | `data` / `<DATA_DIR>/subgate.db` | 数据目录与 SQLite 路径（支持 `:memory:`） |
| | `ADMIN_PASSWORD` | 无 | 初始密码（未设时 release 为 `password`，debug 为 `pw`）；数据库密码优先 |
| | `SESSION_TTL_HOURS` | `168` | 会话有效期（小时） |
| | `UPSTREAM_TIMEOUT_MS` | `25000` | 单次上游超时（毫秒） |
| | `CLEANUP_INTERVAL_SEC` | `3600` | 日志清理巡检间隔（秒） |
| | `REDIRECT_ROOT_TO_ADMIN` | `true` | 管理口 `/` 是否跳转 `/admin/` |
| | `SUBGATE_SECRET_KEY` | 无 | 加密后端 Token 与 TOTP 密钥（未设时由 `db.key` 兜底；设置后勿更换） |
| | `TZ` | `Asia/Shanghai` | 时区 |
| 防护 | `RATE_LIMIT_ENABLED` / `MAX` / `WINDOW_SEC` | `true` / `60` / `60` | 按 IP 限流 |
| | `AUTO_BAN_ENABLED` / `THRESHOLD` / `DURATION_MIN` | `false` / `120` / `60` | 自动封禁 |
| | `SUB_ID_RATE_LIMIT_ENABLED` / `MAX` / `WINDOW_SEC` | `false` / `120` / `60` | 按订阅 ID 限流 |
| | `LOG_RETENTION_DAYS` / `LOG_MAX_ROWS` | `30` / `200000` | 日志保留天数与行数上限 |
| 规则与地区 | `GEO_MODE` / `GEO_LOCAL_DB_PATH` | `online` / 空 | 归属地模式（`online`/`local`/`auto`/`off`）与 MMDB 路径 |
| | `REGION_POLICY_GEO_FALLBACK` / `CONFLICT` | `true` / `name_first` | 地区识别服务器 IP 补位与冲突策略（`name_first`/`geo_first`） |
| | `REGION_PRIORITY` | 空 | 动态地区组 ISO2 优先级列表 |
| | `BUILTIN_RULES_ENABLED` / `BUILTIN_FETCH_MODE` | `true` / `auto` | 内置规则开关与拉取模式（`auto`/`self_hosted`/`mirror`） |
| 其它 | `PUBLIC_BASE_URL` / `VERSION_PROVIDER` | 空 | 对外展示/分享基址与页脚版权名 |
| | `NODE_MASK_ENABLED` / `NODE_MASK_PUBLIC_BASE_URL` | `false` / 空 | 节点脱敏开关与后端可达回调基址 |
| | `ALERT_WEBHOOK_URL` / `ALERT_COOLDOWN_SEC` | 无 / `300` | 告警 Webhook 与冷却时间 |
| | `GITHUB_CLIENT_ID` / `GITHUB_REPOSITORY` | 空 | 覆盖内置 Star 验证配置（详见 [STAR_GATE.md](STAR_GATE.md)） |
| | `SSRF_ALLOW_PRIVATE_NETWORKS` | `false` | 允许服务端抓取回环/私网（元数据与链路本地始终禁止） |
| | `DOCKER_API_URL` / `DOCKER_HOST` / `DOCKER_NETWORK` | 空 | Docker 端点与容器网络（已挂载 socket 时优先） |
| | `CONVERTER_AUTO_UPDATE_CHECK_SEC` | `60` | 托管转换器自动更新检查间隔（秒） |

## 3. 后台功能一览

| 分组 | 页面 | 核心能力 |
| --- | --- | --- |
| 监控 | 运行概览 / 请求日志 | 趋势统计、缓存命中、实时日志（SSE）、详情与一键拉黑 |
| 订阅 | 订阅统计 / 订阅源 / 聚合分组 | 按订阅汇总流量/到期；批量管理订阅源、查看节点、聚合分组（支持按地区自动重命名、规则覆盖、统计与日志） |
| 转换 | 后端池 / 托管转换器 / 规则管理 | 权重轮询/最快优先/固定路由/灰度/熔断/权重建议；Docker 转换器全生命周期；规则编排与检验 |
| 安全 | 防护与日志 / 黑名单 / 节点脱敏 | 限流、自动封禁、可信代理、日志保留；六类黑名单；脱敏任务明细与还原校验 |
| 系统 | 网络设置 / 公开服务配置 / 公告 / 短链管理 / 告警通知 / 安全与维护 | 出站代理（直连/系统/代理）与出口检测；品牌与默认命名；Markdown 公告；短链；Webhook；密码/TOTP/Star 验证/导入导出/存储清理/版本 |

**常用细节**：
- **默认订阅命名**：模板默认 `{brand}-{date}-{time}`（`Asia/Shanghai` 实时计算），可在「公开服务配置 → 站点品牌」修改；公开页留空或聚合分组名为中文时自动回退。
- **公告**：最多 20 条（标题 ≤120、正文 ≤4000），支持安全 Markdown（禁止原始 HTML）与时间窗；公开页最多展示 3 条，其余折叠。
- **规则中心**：内置可编辑可恢复的「基于 CM_Online_Full_CF 动态增强规则」（ID `subgate-default`）；CM/ACL 静态包可从 `docs/cm-acl-rule-configs.json` 批量导入。详见 [RULE_ENGINE.md](RULE_ENGINE.md)。
- **隐私脱敏与 Star 验证**：订阅地址默认保留域名打码，关闭脱敏需完成内置零配置 GitHub Star 验证。详见 [STAR_GATE.md](STAR_GATE.md)。
- **内存缓存**：仅缓存成功结果，支持并发请求合并与全池失败旧缓存回退；响应头带 `x-subgate-cache` 与 `x-subgate-attempts`。
- **托管转换器（仅 Docker）**：内置社区增强版 `asdlokj1qpi23/subconverter`，支持蓝绿更新、一键回滚与容器级网络/挂载/DNS/Hosts 配置。

## 4. 管理 API

认证方式：`POST /api/admin/login` 获取 `sg_session` Cookie；未开启 TOTP 时也可使用 `Authorization: Bearer <管理密码>`（开启 TOTP 后禁止密码 Bearer）。认证失败共用每 IP 5 次/分钟限速。

| 模块 | 主要路径（前缀 `/api/admin/`） |
| --- | --- |
| 认证安全 | `login`、`logout`、`me`、`password`、`security/totp`（`/setup`/`/enable`/`/disable`） |
| 监控日志 | `stats`、`events`（SSE）、`logs`、`logs/{id}`、`logs/storage`、`subscriptions`、`audit`、`storage`（`/cleanup`） |
| 防护与设置 | `blacklist`、`short-links`、`settings`（`/remote-config-import`）、`network/proxy-check`、`node-mask/status`（`/tasks/{id}`） |
| Star 验证 | `star/status`、`star/device/start`、`star/device/poll`、`star/refresh`、`star/reset`、`subscription-url-mask` |
| 后端与转换器 | `backends`（`/{id}/probe`、`/weight-suggestions`）、`backend/status`、`routing`、`cache`、`converters/*` |
| 规则中心 | `rules`（`/{id}/publish`、`/{id}/public-config`、`/restore-preset`、`/sources`、`/parse`、`/validate`、`/preview`、`/inspect`） |
| 聚合订阅 | `aggregation/sources/*`、`aggregation/profiles/*`（含 `nodes`/`stats`/`logs`/`short-links`/`reset-token`） |
| 运维 | `config/export`、`config/import`、`alerts/settings`、`alerts/test`、`version/check`、`ip-geo`、`region-diagnostics` |

## 5. 指标与告警

- **`/metrics`**（仅管理端口且需认证）：暴露构建信息、运行时间、请求计数（放行/拦截/限流/错误/切换）、缓存指标（命中/未命中/合并/旧缓存）、空节点重试与地区策略指标。
- **告警 Webhook**：覆盖后端熔断、后端恢复、全池不可用三类事件，支持在「告警通知」页发送测试。

## 6. 数据与备份

所有数据保存在 `DB_PATH`（SQLite，含 `settings`、`request_logs`、`backends`、`blacklist`、`short_links`、`agg_sources`、`agg_profiles`、`converter_instances`、`star_sessions`、`admin_audit`、`admin_remember_tokens`、`ip_geo`）。

> 备份与迁移时**必须同时保留 `subgate.db` 与同目录的 `db.key`**（及已配置的 `SUBGATE_SECRET_KEY`），否则已加密的订阅地址、Token 与 Star 会话无法解密。

## 7. 已知限制

- 托管转换器仅支持 Docker，不再支持本地进程模式。
- 规则检验为静态分析，不发真实代理请求；公开页仅可见已发布且被引用的规则。
- 动态地区分组与动态移除策略组仅对 Clash / Mihomo 生效；其他客户端仅使用静态规则。
- 「移除仅含 DIRECT 的策略组」默认开启：成员全为 `DIRECT` 的策略组不再输出，引用它的成员与规则自动改指 `DIRECT`，路由结果不变。
- 「系统代理」读取进程环境变量代理，不读取 Windows 注册表 / WinHTTP 设置。
