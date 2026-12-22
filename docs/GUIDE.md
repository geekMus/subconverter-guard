# Subgate 使用与配置指南

本文档描述项目的功能、配置项、后台页面、管理 API 与行为语义，不包含开发 / 验收过程记录。

- 第一次接触项目：先读 [README](../README.md)。
- 部署上线：见 [DEPLOY.md](DEPLOY.md)。
- 开发、检查与发版：见 [development.md](development.md) 与 [operations.md](operations.md)。

---

## 1. 项目定位

**Subgate** 是从零独立设计并实现的订阅转换防护网关与运维控制台，并非现有管理面板或订阅转换网关项目的衍生版本（文中提及 subconverter 仅指可对接的兼容转换器协议与引擎镜像）；它在同一进程内提供两个相互独立的监听面：

- **公网转换入口（`HOST:PORT`，默认 `0.0.0.0:27100`）**：仅提供 subconverter 兼容的公开只读接口（`/sub`、`/convert` 等，仅允许 `GET`/`HEAD`）与 `/healthz`，响应带 `Access-Control-Allow-Origin: *` 并支持 `OPTIONS` 预检；`/version` 由本服务直接生成（不访问上游）并支持提供者名称配置；负责识别真实客户端 IP、订阅信息、黑名单、请求限流和请求日志。公网根路径 `/` 提供公开入口页（顶部 header 只含图标、项目名和主题切换；中间展示公开转换入口与复制按钮，并内置简洁使用说明：如何拼接 `/sub` 转换地址、常用参数与可复制示例；不显示仓库地址、底部链接、构建信息、额外接口入口与管理入口），403/404 使用极简错误页；`/healthz` 仅返回 `{"ok":true}`，不暴露构建信息、内部地址或错误细节；管理页面、管理 API、指标以及非 API 模式的 `/get`、`/getlocal`、`/version.json`、`/humans.txt` 在此端口一律不提供。
- **内部管理后台（`ADMIN_HOST:ADMIN_PORT`，默认 `127.0.0.1:27101`）**：提供内嵌 Vue 3 管理后台（`/admin/`）、全部 `/api/admin/*`、Prometheus `/metrics` 与 `/healthz`。管理面通过管理员密码登录保护（登录页只需输入密码，管理员账号固定）；未配置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，首次登录后请立即在后台「系统 → 管理密码」中修改并持久化到数据库（启动日志与后台会持续提醒）；默认仅监听本机回环。
- 两个监听共享同一进程、SQLite 数据库、后端池、缓存、限流状态与告警配置；可管理多个 subconverter 后端，按设置分配请求、出错自动切换、恢复后自动重新启用，并提供告警通知与操作记录。

```text
公网客户端 → subgate public :27100（HOST:PORT）
               ├─ subconverter 兼容公开接口（/sub、/convert 等，含 CORS 预检）+ 本地生成的 /version + /healthz
               ├─ 防护：黑名单 / IP 限流 / 订阅 ID 限流 / 请求日志
               ├─ 分配：结果缓存 / 选择后端 / 自动切换 / 总等待上限
               ├─ 后端：subconverter A、B、C …（按权重轮询、优先最快后端或固定后端）
               └─ /admin、/api/admin/*、/metrics、/ 均不可见

内网管理员 → subgate admin :27101（ADMIN_HOST:ADMIN_PORT，默认 127.0.0.1）
               ├─ /admin/ 内嵌控制台（管理员密码登录；未配置 ADMIN_PASSWORD 时默认密码为 password，请及时修改）
               ├─ /api/admin/*、/metrics、/healthz（API 与指标需登录）
               └─ / 与 /admin 重定向到 /admin/（REDIRECT_ROOT_TO_ADMIN）
```

一次请求只会交给一个健康后端完成，不会合并多个后端的转换结果；同一后端池中的 subconverter 应保持相同配置与规则集。

---

## 2. 核心功能

- **请求日志**：记录客户端 IP、User-Agent、目标格式、远程配置、完整请求地址（协议、主机、路径与原始查询参数；仅在开启反向代理 IP 透传时采信 X-Forwarded-Proto / X-Forwarded-Host）、状态码、耗时、响应大小、实际使用的后端、每次尝试、自动切换与缓存使用情况，并实时更新；列表与详情均可查看完整请求地址，详情支持一键复制，详情弹窗会标记后端响应是否识别为订阅配置。请求日志列表/详情、概览高频客户端 IP 与操作记录显示 IP 归属地（国家/地区/城市/运营商/ASN，支持 IPv4/IPv6；内网与回环地址本地标注；公网并发查询 ipinfo.io、ip2location.io、ipwho.is（中文）、ip.sb、geojs，按来源权重、国家与 ASN 一致性及经纬度聚类加权打分合并结果（离群来源降权，可信来源的中文地名优先保留），结果缓存 30 天；旧版单来源在线缓存首次查询时自动刷新，全部来源失败则沿用旧缓存）。只有后端返回可识别的订阅配置时，才确认并记录订阅地址、域名、订阅 ID 与流量信息；非订阅响应、被拦截或失败的请求不写入这些订阅字段，订阅统计和概览排行也只统计已确认的订阅响应。可识别的订阅响应还会解析节点数量（支持 Clash / Surge / Quantumult X、sing-box / V2Ray JSON 与明文/Base64 节点链接，无法识别格式时为空）并写入日志与订阅汇总（取最近一次可识别值）。
- **黑名单**：IP、IP 网段（CIDR）、域名（含子域）、订阅地址、订阅 ID、客户端标识（UA）六类规则；支持永久/临时加入黑名单与自动封禁。
- **请求限流**：按客户端 IP 统计窗口内的请求次数；也可按订阅 ID 单独限制。后台定时清理按当前配置的统计窗口（最长 1 小时）保留内存计数，不会提前清空长窗口内的请求记录。
- **多后端**：后台增删改后端、权重、启用/停用、暂停接新请求、单独超时；旧环境变量自动迁移为默认后端。
- **分配方式**：按权重轮询、优先最快后端或固定后端；支持按订阅 ID 让一定比例的请求优先试用指定后端。
- **自动切换与暂停**：按错误类型决定是否重试，受总等待上限约束；连续失败达到次数后自动暂停，等待结束后放行一次试探请求，成功即恢复；全部后端暂停时仍允许一次试探。
- **结果缓存**：只在内存中缓存成功结果；相同请求同时到达时只发一次后端请求；全部后端出错时可返回旧缓存。
- **运维功能**：逐后端或全部检测连接、重载配置、刷新规则、清除后端缓存，并可清空网关结果缓存；配置导入导出；操作记录；Token 加密保存。
- **监控与告警**：Prometheus `/metrics`（仅管理端口）、Webhook 告警（generic / feishu / wecom / telegram）、订阅统计。
- **双端口隔离与安全边界**：公网端口仅 subconverter 兼容公开接口与单屏项目门户可达（含 `/convert` 与 CORS 预检；`/version` 由本服务本地生成；`/` 展示顶部 header（图标、项目名、主题切换）、公开转换入口与内置使用说明（拼接 URL 步骤、常用参数、可复制示例），不含底部链接、仓库地址、构建信息、额外接口入口与管理入口），浏览器访问公网 403/404 时返回同风格说明页；`/admin`、`/api/admin/*`、`/metrics`、`/get`、`/getlocal` 等返回 404；`/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 在公网端口返回 403，仅管理员通过后台逐后端触发。管理端口使用管理员密码登录保护（HttpOnly Cookie 会话、登录失败限速）；未设置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，首次登录后请立即在后台「系统 → 管理密码」修改并以加盐哈希持久化（启动日志与后台会持续提醒），默认只监听 `127.0.0.1`。

### 会被转发的路径

对外按 subconverter 兼容协议转发以下公开接口：

`/sub`、`/sub2clashr`、`/surge2clash`、`/getprofile`、`/getruleset`、`/render`、`/convert`、`/qx-rewrite`、`/qx-script`。

转发到上游时会过滤 Cookie、Authorization 与转发类请求头，并将浏览器类 User-Agent（`Mozilla/...`）固定替换为 `clash-verge/v2.6.0`（Clash Verge Rev 最新版 UA，兼容 `target=auto`），避免订阅源站拒绝浏览器 UA 导致空结果；其他客户端 UA 原样透传。上游返回 `400 No nodes were found!`（常见于源站临时拦截或 Cloudflare 挑战）时，GET/HEAD 请求会自动重试最多 3 次，不改变后端健康状态，并在请求日志中记录每次尝试（`empty_nodes`）。

- `/version` 不转发上游，由本服务直接生成并返回 `text/plain`（支持 `GET`/`HEAD`，`Cache-Control: no-store`）：
  - 版本号采用纯日期格式：发布为 `YYYY.MM.DD`（同一天再次发布自动递增 `.1`、`.2`…），开发构建为 `YYYY.MM.DD+dev`。镜像发布工作流按 `Asia/Shanghai` 当天日期自动计算版本，并通过构建参数 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 注入镜像；本地构建按 `APP_VERSION` 环境变量 → 仓库根目录 `VERSION` 文件 → 与当前提交精确匹配的日期 git tag（如 `v2026.12.19`）→ 当前日期 `+dev` 解析，提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，其次取 git，缺失时为 `unknown`。
  - 后台侧栏版本胶囊可点击打开「版本信息」弹窗：显示当前版本与最新 GHCR 日期版本标签、检查是否落后、提供手动检查更新以及 GitHub 仓库 / 镜像仓库链接；发现新版本时版本胶囊高亮并显示提示点。`GET /api/admin/version/check` 通过 GHCR 匿名拉取凭据读取公共标签列表并比较日期版本号，网络不可用时返回错误信息但不影响页面其他功能。
  - 默认：`subgate v<版本号>`；
  - 在后台「设置 → 公开 /version 标识」填写提供者名称（如 `mus`）后返回 `subgate v<版本号> provided by mus`，保存后立即生效。
  - 环境变量 `VERSION_PROVIDER` 仅作为尚未保存后台设置时的初始默认值，数据库中的设置优先。
- 所有公网响应仅带 `Access-Control-Allow-Origin: *` 及通用安全响应头（`X-Content-Type-Options: nosniff`、`X-Frame-Options: DENY`、`Referrer-Policy: no-referrer`、`Permissions-Policy` 与严格 CSP），不暴露版本、提交、构建时间或源码归属响应头；首页与 403/404 页面不包含构建元数据、控制台归属日志或内部错误信息。`OPTIONS` 预检返回相应允许方法（`/sub` 为 `GET,HEAD`，其余为 `GET`）与固定允许请求头 `Accept, Content-Type, Authorization`；未知路径的预检返回 404，非允许方法返回 405。
- `/get`、`/getlocal`（非 API 模式接口）不对外暴露；`/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 仍返回 403。

### 两个端口的行为

| 请求路径 | 公网端口（`HOST:PORT`） | 管理端口（`ADMIN_HOST:ADMIN_PORT`） |
|---|---|---|
| subconverter 兼容公开接口（`/sub`、`/convert` 等与预检） | 正常守卫并转发；`OPTIONS` 返回 CORS 预检 | 404 |
| `/version` | 200，本服务本地生成（不访问上游） | 404 |
| `/healthz` | 200，JSON `{"ok":true}` | 200（同左） |
| `/version.json`、`/humans.txt` | 404（已移除） | 404 |
| `/admin`、`/admin/*` | 404 | 内嵌控制台静态资源；开发模式重定向到 Vite |
| `/api/admin/*` | 404 | 登录后管理 API（`/api/admin/login`、`/api/admin/me`、`/api/admin/logout` 公开） |
| `/metrics` | 404 | 登录后 Prometheus 指标 |
| `/` | 200，公开入口页（顶部 header：图标+项目名、主题切换；中间：公开转换入口与复制按钮、内置使用说明（拼 URL 步骤、常用参数与可复制示例）；无仓库地址、底部信息与管理入口） | 默认 307 重定向到 `/admin/`；关闭 `REDIRECT_ROOT_TO_ADMIN` 时返回纯文本提示 |
| `/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` | 403；非 HTML 请求返回纯文本 `Forbidden`，浏览器访问返回同风格 403 说明页 | 404 |
| 其他未知路径 | 404；非 HTML 请求返回纯文本 `Not Found`，浏览器访问返回同风格 404 说明页 | 404 |

---

## 3. 部署与运行概览

生产部署推荐使用 GitHub Actions 发布到 GHCR 的 `linux/arm64` 镜像（`ghcr.io/geekmus/subgate`）。当前仅提供 `linux/arm64` 镜像；如需支持其他操作系统平台或 CPU 架构（例如 `linux/amd64`、`linux/arm/v7` 等），欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 提交 issue 反馈需求。仓库的 `docker-compose.yml` 默认拉取 `latest`，发布 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}:${PORT:-27100}` 公网转换入口与仅宿主机回环可访问的管理后台 `127.0.0.1:${ADMIN_PORT:-27101}:${ADMIN_PORT:-27101}`，并挂载本机 Docker socket 使转换器托管开箱即用。

```bash
# 可选：cp .env.example .env 后按需修改端口、时区等；ADMIN_PASSWORD 留空时默认使用固定初始密码 `password`
docker compose up -d

```

启动后：

- 订阅转换入口（公网）：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台（内部）：`http://127.0.0.1:27101/admin/`（默认仅本机可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server` 后访问）
- 首次启动后端列表为空，不会自动创建默认后端；请登录后台在「后端」页添加外部 subconverter 后端，或在「转换器」页安装托管转换器。

完整的 Docker Compose / `docker run` / DPanel 部署、镜像环境变量默认值、忘记管理员密码的重置方式、端口与反向代理安全边界见 [DEPLOY.md](DEPLOY.md)；从源码构建与热更新开发流程见 [development.md](development.md)。

---

## 4. 环境变量

### 基础与后端地址

| 变量 | 默认值 | 说明 |
|---|---|---|
| `TZ` | `Asia/Shanghai`（镜像默认） | 容器时区；`docker-compose.yml` 通过 `TZ` 变量透传，可由 `.env` 覆盖 |
| `HOST` / `PORT` | `0.0.0.0` / `27100` | 对外转换入口监听地址与端口 |
| `ADMIN_HOST` / `ADMIN_PORT` | `127.0.0.1` / `27101` | 内部管理监听地址与端口；管理端需管理员密码登录，建议仅限可信网络可达 |
| `ADMIN_PASSWORD` | 空（debug 开发构建默认 `pw`） | 可选的管理员初始密码；release/Docker 未设置时默认使用固定初始密码 `password`，并在启动日志与后台持续提醒修改，首次登录后请立即在后台「系统 → 管理密码」修改；后台修改后的密码以加盐哈希保存在数据库并优先于环境变量与默认值；debug 构建未设置时默认使用 `pw` |
| `SESSION_TTL_HOURS` | `168` | 管理登录会话有效期（1–2160 小时）；未勾选“保持登录”时生效，勾选“保持登录”固定 30 天并滑动续期 |
| `VERSION_PROVIDER` | 空 | `/version` 提供者名称的初始默认值；后台「设置 → 公开 /version 标识」保存后以数据库为准 |
| `UPSTREAM_TIMEOUT_MS` | `25000` | 单个后端请求的总等待上限（范围 1000–120000，最终以首次初始化时的默认值为准）；后端不再通过环境变量初始化，首次启动列表为空，请在后台「后端」页添加 |
| `DATA_DIR` | `data` | 数据目录，默认数据库位于 `data/subgate.db` |
| `DB_PATH` | 自动 | 可显式指定 SQLite 路径，`:memory:` 用于临时内存库 |
| `CLEANUP_INTERVAL_SEC` | `3600` | 后台清理任务间隔（过期日志、黑名单、操作记录）；空闲页超过 8 MiB 时后台自动 VACUUM 回收空间 |
| `REDIRECT_ROOT_TO_ADMIN` | `true` | 管理端口访问 `/` 是否重定向到 `/admin/`（公网端口返回公开入口页（含内置使用说明）） |
| `DEV_FRONTEND_URL` | 空 | 开发模式：设置后管理端口的 `/admin` 返回 302 到 Vite 地址（如 `http://127.0.0.1:27102`），生产留空 |
| `SUBGATE_SECRET_KEY` | 空 | 设置后，新保存的后端 Token 会加密存入数据库；丢失该密钥将无法解密旧 Token |
| `DOCKER_API_URL` | 空（自动检测本机 socket） | Docker 连接回退地址（远程 Docker 或 `docker-socket-proxy` 加固层使用），支持 `unix:///var/run/docker.sock`、`npipe:////./pipe/docker_engine`、`tcp://`、`http(s)://`；已挂载本机 `/var/run/docker.sock` 时优先自动检测本机 socket，无需配置 |
| `DOCKER_HOST` | `unix:///var/run/docker.sock`（镜像 ENV 默认；二进制直接运行留空时自动检测本机 socket） | `DOCKER_API_URL` 未设置时的标准 Docker 环境变量（格式相同）；仅在未检测到已挂载本机 socket 时作为回退 |
| `DOCKER_SOCKET_PATH` | `/var/run/docker.sock` | 仅 `docker-compose.yml` 使用：以读写（rw）权限挂载到容器内 `/var/run/docker.sock` 的宿主机 socket 路径（rootless/自定义路径时调整） |
| `DOCKER_NETWORK` | 空 | 托管转换器默认 Docker 网络（高级回退）；留空自动识别 subgate 容器所在网络，无法识别时回退 `bridge`；后台 Docker 设置不提供默认网络项，默认始终自动 |
| `CONVERTER_AUTO_UPDATE_CHECK_SEC` | `60` | 自动更新后台扫描间隔（10–3600 秒） |

### 防护与请求限流

| 变量 | 默认值 | 说明 |
|---|---|---|
| `RATE_LIMIT_ENABLED` | `true` | 是否启用按 IP 的请求限流 |
| `RATE_LIMIT_MAX` | `60` | 单个 IP 在统计窗口内最多允许的请求数 |
| `RATE_LIMIT_WINDOW_SEC` | `60` | IP 限流的统计窗口（秒） |
| `AUTO_BAN_ENABLED` | `false` | 连续触发次数达到设定值后是否自动临时封禁 IP |
| `AUTO_BAN_THRESHOLD` | `120` | 连续触发多少次后自动封禁 |
| `AUTO_BAN_DURATION_MIN` | `60` | 自动封禁时长（分钟） |
| `LOG_RETENTION_DAYS` | `30` | 日志最长保留天数（1–3650 天）；超过天数的日志会自动删除 |
| `LOG_MAX_ROWS` | `200000` | 日志最大保留条数（1000–10000000 条）；超过后优先清理最旧日志 |
| `SUB_ID_RATE_LIMIT_ENABLED` | `false` | 是否按订阅 ID 单独限制请求频率 |
| `SUB_ID_RATE_LIMIT_MAX` | `120` | 单个订阅 ID 在统计窗口内最多允许的请求数 |
| `SUB_ID_RATE_LIMIT_WINDOW_SEC` | `60` | 订阅 ID 限流的统计窗口（秒） |
| `GEO_MODE` | `online` | IP 归属地初始查询模式：`online` / `auto` / `local` / `off`（后台「设置 → IP 归属地」保存后以数据库为准） |
| `GEO_LOCAL_DB_PATH` | 空 | 本地 MaxMind MMDB 文件路径初始值（如 `/data/GeoLite2-City.mmdb`；后台设置保存后以数据库为准） |
| `SNAPSHOT_ENABLED` | `true` | 是否自动保存可识别的订阅响应原文并解析节点（后台「设置 → 订阅快照」保存后以数据库为准） |
| `SNAPSHOT_RETENTION_DAYS` | `30` | 订阅快照最长保留天数（1–3650 天，按最近出现时间计算） |
| `SNAPSHOT_MAX_COUNT` | `1000` | 订阅快照最大保留条数（1–100000 条）；超过后优先清理最旧快照 |
| `SNAPSHOT_MAX_TOTAL_MB` | `200` | 订阅快照压缩存储总容量上限（1–10240 MB）；超出时优先清理最旧快照，至少保留最新一条 |

订阅识别完全自动，无需配置参数名或正则：网关收到后端响应后，根据响应头（`Subscription-UserInfo`、`Profile-Update-Interval`）与内容特征（Clash YAML、Surge / Quantumult X 配置段、sing-box / V2Ray JSON、SSD、节点链接或 Base64 节点链接）判断该响应是否为订阅配置。只有确认是订阅配置时，才从请求的来源地址中提取订阅地址、域名、订阅 ID（自动匹配常见参数名 `id/sub_id/subid/token/sub/key/subscribe`、`/s/`、`/sub/`、`/subscribe/`、`/link/`、`/profile/` 短链路径、UUID、长十六进制串或长随机混合串，以及 `/getprofile?name=`）与流量信息并写入日志与订阅统计；被拦截、失败或非订阅响应不会写入这些订阅字段，也不会出现在订阅统计与概览排行中，原始查询参数仍保留在日志中用于排错。订阅页按订阅 ID 汇总请求次数、节点数量（最近一次可识别值）、流量、到期时间、域名及完整订阅地址，默认展示最新地址，更多历史地址通过加高弹窗查看；支持搜索地址、复制订阅 ID / 地址以及直接加入黑名单（订阅 ID 或订阅地址）。点击任意订阅行、操作列「详情」按钮或手机端行内「详情」链接会打开订阅详情弹窗，顶部显示请求次数、节点数、流量、到期与首次出现摘要，下方复用请求日志详情组件展示最近一次请求的完整数据（`latestLogId` 对应日志）；弹窗同时展示最近 50 条请求列表（点击切换详情）以及节点数、流量使用百分比趋势图。升级前已记录的历史订阅没有节点数量，显示为 `—`，且不会自动回填旧日志。

以上防护项均可在后台「设置」页动态修改并立即生效（数据库值优先于环境变量）。反向代理 IP 透传（是否信任请求头及可信代理 IP/CIDR 列表）同样在后台「设置 → 访问防护 → 反向代理 IP 透传」配置并持久化到数据库，不再读取环境变量；默认可信代理仅 `127.0.0.1,::1`，建议只填写实际反向代理的精确 IP。IP 归属地查询模式与本地 MMDB 路径在后台「设置 → IP 归属地」配置并持久化到数据库（支持 `online` / `auto` / `local` / `off`；`online` 并发查询 ipinfo.io、ip2location.io、ipwho.is、ip.sb、geojs 并加权投票，`auto` 本地未命中时同样走多源投票，`local` 模式不发起任何外部请求，`off` 仅展示已缓存结果与本地特殊地址标注；旧版单来源在线缓存在首次查询时自动刷新，全部来源失败时沿用旧缓存；本地库支持 MaxMind GeoIP2/GeoLite2 City `.mmdb` 与 IPv4/IPv6）。

订阅快照：每次后端响应被确认为订阅配置（2xx 且识别为订阅）时，网关会把原始响应原文与解析出的节点列表异步保存到 `subscription_snapshots` / `subscription_nodes`（单个响应超过 4 MiB 时跳过；按订阅 + 响应 SHA-256 去重，并累计 `seenCount` 与 `lastSeenAt`）。原始响应默认 gzip 压缩，配置 `SUBGATE_SECRET_KEY` 时额外使用 AES-256-GCM 加密；更换或丢失密钥会导致已加密快照无法下载解密。默认保留 30 天 / 1000 条 / 200 MB，后台清理任务按 `SNAPSHOT_RETENTION_DAYS`、`SNAPSHOT_MAX_COUNT`、`SNAPSHOT_MAX_TOTAL_MB` 自动清理（至少保留最新一条），也可在「系统 → 存储与数据」按类别清空（`subscriptionSnapshots`）或通过 API 删除单条。可解析格式包括 Clash YAML `proxies`、sing-box / V2Ray JSON（`outbounds` / `proxies` / `servers`）、Surge `[Proxy]`、Quantumult X `[server_local]` 以及明文或 Base64 的 vmess / vless / trojan / ss / ssr / hysteria2 / tuic 等节点链接；无法识别、解析失败或仅包含 `proxy-providers` 外部提供者的配置会保留原始快照并记录解析状态与错误原因。仅保存经过 subgate 且被确认为订阅的响应，被拦截、失败或非订阅响应不保存；同一订阅的不同 `target` 若响应内容不同会作为不同快照保存。查看快照时可自动与同一订阅的上一版本（优先相同 `target`）对比节点差异，按新增 / 移除 / 变更 / 未变统计；变更会标出名称、协议、服务器、端口与配置参数变化。配置 `ALERT_WEBHOOK_URL` 后，新快照检测到节点变化会自动发送一条 `warn` 级别 Webhook 告警（去重键只包含订阅哈希，不暴露订阅凭据）。

### 告警

| 变量 | 默认值 | 说明 |
|---|---|---|
| `ALERT_WEBHOOK_URL` | 空 | 告警接收地址初始默认值；后台「通知」页保存后以数据库配置为准（留空保存即关闭告警） |
| `ALERT_WEBHOOK_TYPE` | `generic` | `generic` / `feishu` / `wecom` / `telegram` 初始默认值 |
| `ALERT_TELEGRAM_CHAT_ID` | 空 | Telegram 的 chat id（URL 形如 `https://api.telegram.org/bot<token>/sendMessage`） |
| `ALERT_COOLDOWN_SEC` | `300` | 同一事件多少秒内不重复通知 |

后台「通知」页可直接配置 Webhook 地址、类型、Telegram Chat ID 与相同告警冷却时间，保存后无需重启立即生效并持久化到数据库（Webhook 地址留空保存即关闭告警）；该页面为独立菜单，同时展示当前告警状态、触发事件与支持的通知渠道说明。

触发事件：后端被自动暂停、连接检测失败、连接检测恢复、后端恢复接收请求、全部后端不可用、订阅节点发生变化（新快照对比上一版本出现新增 / 移除 / 变更，按订阅哈希去重并受冷却时间限制）、订阅即将到期（7 天内）/ 已过期、订阅流量达到 80% / 用尽。订阅相关告警按订阅哈希与状态档位去重，消息中的订阅标识会脱敏，不发送完整订阅 Token。后台「通知」页可发送测试告警。

---

## 5. 分配与缓存设置

可在后台「后端 → 分配与缓存设置」修改，保存在 SQLite 数据库的 `routing` 配置中。

| 字段 | 默认值 | 范围 / 说明 |
|---|---|---|
| `strategy` | `weighted_rr` | `weighted_rr` 按权重轮询；`least_latency` 优先最快后端；`sticky` 固定后端 |
| `maxAttempts` | `2` | 1–5，包含第一次请求；POST 等非 GET/HEAD 请求始终只尝试一次 |
| `attemptTimeoutMs` | `10000` | 500–120000；单次请求超时（可被后端的单独超时覆盖） |
| `totalTimeoutMs` | `25000` | 500–600000；所有尝试共用的总等待上限，不会叠加，且不能小于 `attemptTimeoutMs` |
| `probeIntervalSec` | `15` | 5–3600；自动检测后端是否可用的间隔 |
| `failureThreshold` | `3` | 1–100；连续失败多少次后自动暂停 |
| `cooldownSec` | `30` | 1–3600；自动暂停后等待恢复的时间，结束后放行一次试探请求 |
| `stickyKey` | `sub_id` | `sub_id` / `url` / `ip`（固定依据），仅在“固定后端”时使用 |
| `canaryBackendId` / `canaryPercent` | 空 / `0` | 试用后端与 0–100 比例，按订阅 ID 分配 |
| `cacheEnabled` | `false` | 是否缓存转换结果（仅内存） |
| `cacheTtlSec` | `60` | 1–86400；缓存有效期 |
| `cacheMaxEntries` | `512` | 1–10000；最多缓存条数（超出后清理最旧条目） |
| `cacheMaxBodyBytes` | `2097152` | 1024–67108864；返回内容超过该大小时不缓存 |
| `cacheStaleIfError` | `true` | 后端出错或全部失败时返回过期缓存 |

### 错误分类与自动切换

| 后端返回 | 处理 |
|---|---|
| 连接失败 / 超时 / 返回内容读取失败 | 视为失败，切换到下一后端 |
| `429` / `5xx` | 视为失败并切换后端；全部尝试仍失败时返回最后一个后端响应 |
| `4xx`（除 429） | 不重试、不计入自动暂停，原样返回 |
| `2xx` / `3xx` | 成功（3xx 不跟随跳转，直接透传） |
| 全部后端已暂停 | 允许放行一次试探请求；仍失败返回 502 |

### 缓存行为

- 仅缓存 `GET`、无请求体、后端返回 2xx、大小不超过上限的结果；不缓存 `Set-Cookie`。
- 缓存键为 `path + "?" + query_raw`（参数顺序不同视为不同键）。
- 相同请求同时到达时，只由第一个请求访问后端，其余请求等待并复用结果；第一个请求取消时会由等待者接手。
- 后端出错时返回旧缓存的保留上限为 `max(有效期 × 10, 3600 秒)`。
- 清空结果缓存的时机：清除后端缓存（`flushcache`）、新增/编辑/删除后端、修改分配与缓存设置、导入配置，或点击后台「清空结果缓存」。
- 响应头 `x-subgate-cache` 取值：`hit` / `miss` / `coalesced` / `stale`；`x-subgate-attempts` 为实际尝试次数。

---

## 6. 管理后台

管理后台仅在管理监听端口提供：`http://<admin-host>:<ADMIN_PORT>/admin/`（默认 `http://127.0.0.1:27101/admin/`）。首次打开会显示登录页，只需输入管理员密码（管理员账号固定，无需用户名）：未设置 `ADMIN_PASSWORD` 时，默认管理密码为 `password`；首次登录后请在「系统 → 管理密码」中立即修改，修改后的密码以加盐哈希保存在数据库，重启后保持不变（启动日志和后台会持续提醒直到修改）。登录成功后通过 HttpOnly Cookie（`sg_session`，`SameSite=Strict`）保持会话，顶栏右侧可退出登录。登录页支持“保持登录（30 天免登录）”（默认勾选）：勾选后服务端生成随机登录凭证，仅在 SQLite 中保存其 SHA-256 哈希，不保存明文密码；Cookie 有效期 30 天，服务重启后仍可自动登录。每次打开后台校验会话（`GET /api/admin/me`）会把数据库过期时间与 Cookie 同时顺延 30 天，实现滑动续期；未勾选时使用 `SESSION_TTL_HOURS` 会话且仅保存在进程内存，服务重启后需要重新登录。退出登录或修改管理密码会立即撤销相应的记住登录凭证（修改密码会撤销全部会话）。管理员密码使用 Argon2id 哈希存储（旧 SHA-256 哈希在成功登录时自动升级）；可在「系统」页启用 TOTP 两步验证，启用后登录需同时输入 6 位两步验证码；Bearer 认证失败与登录失败共用每 IP 5 次/分钟限速（包括 `GET /api/admin/me` 的 Bearer 校验）。

- **概览**：关键指标（今日请求、已拦截、活跃 IP、平均耗时；卡片内补充所选统计窗口的请求与缓存、黑名单与请求限流、独立客户端数、后端异常与自动切换）、每小时趋势图（支持切换近 24 小时 / 近 7 天，7 天视图标签带日期）、后端状态列表、高频客户端 IP / 订阅 ID / 订阅域名排行（可直接查看日志或加入黑名单）；没有请求时展示三步快速开始引导。登录后页面可见时每 15 秒静默刷新概览与后端状态（不闪烁、不打断操作）。
- **请求日志**：按客户端 IP、订阅 ID、域名、目标格式、后端、处理结果与时间范围（全部 / 近 1 小时 / 近 24 小时 / 近 7 天 / 近 30 天）筛选，关键词同时匹配请求地址、路径、查询参数、后端名称与错误信息（修改条件后需点击“筛选”应用，实时更新、按当前筛选条件流式导出全部匹配日志（CSV/JSON，CSV 含 `node_count` 与 `request_url` 列，并对公式起始字符加前缀防止表格公式注入）与结果列表统一使用已应用的条件）；实时更新、清空日志（仅清空请求日志，不影响订阅快照、黑名单、后端与系统设置）；表格标记“切换×N”与缓存状态，列包含客户端 IP、处理结果、请求地址、订阅 ID、上游订阅地址、目标格式与耗时，操作列提供详情与加入黑名单按钮（点击行或详情按钮均可打开）；请求详情使用居中弹窗（固定头部与底部操作区，内容区可滚动），展示请求信息（客户端 IP、请求方法、完整请求地址与一键复制、目标格式、User-Agent）、匹配到的黑名单规则、后端尝试记录、订阅节点数、订阅 ID/上游订阅地址/上游订阅域名、远程配置、订阅流量信息与错误详情。
- **黑名单**：按类型筛选并显示数量、启用/停用开关、删除确认；支持临时有效期。
- **订阅**：按订阅 ID 汇总请求次数、节点数量、流量使用进度、到期时间（7 天内到期/已过期提醒）、关联域名；支持搜索、按状态筛选（7 天内到期 / 已过期 / 流量紧张 ≥ 80%）、按最近出现 / 到期时间 / 流量使用 / 请求次数排序与加入黑名单，并可导出当前时间范围内订阅汇总 CSV / JSON（列表最多展示最近 500 个订阅，达到上限时汇总会标注统计范围）。点击任意行、操作列「详情」按钮或手机端行内「详情」链接（聚焦行后按 Enter/空格亦可）打开订阅详情弹窗，展示订阅摘要、节点数与流量趋势图、订阅快照（可切换历史版本、查看节点名称/协议/服务器/端口/原始配置详情、自动或手动选择任意历史快照对比新增/移除/变更节点、下载原始响应以及二次确认后删除单条快照，删除不影响请求日志与订阅统计）和最近 50 条请求列表，点击历史请求可切换下方请求详情（复用请求日志详情组件）；表格中的复制、加入黑名单、详情与查看全部地址按钮不会触发额外行点击。
- **后端**：后端状态汇总（缓存开启或存在缓存时显示缓存命中条）、分配与缓存设置（使用统一草稿保存栏，修改后即使后端池刷新也不会覆盖未保存内容，支持放弃/保存）、顶部工具（刷新、全部检测、全部重载、清除后端缓存）、后端卡片（状态、请求/失败/接手/延迟、12 小时迷你柱状图、权重、超时、版本、最近检测时间、错误信息、启用与“暂停接新请求”开关、检测连接/重载配置/刷新规则/清除后端缓存/编辑/删除）、添加/编辑后端弹窗。
- **设置**：双列紧凑布局，按“站点品牌（站点名称、在品牌图标处点击或拖入 PNG/JPG/WebP/SVG/ICO/GIF/AVIF 图标并自动压缩，可恢复默认）/ 访问防护（请求限流、自动封禁、订阅 ID 限流、反向代理 IP 透传）/ 公开 /version 标识（提供者名称）/ IP 归属地（查询模式与本地数据库路径）/ 订阅快照（开关、保留天数、最大条数、总容量上限）/ 日志保留”分组，关闭的配置项自动折叠隐藏输入框，避免无关配置占位；订阅识别完全自动，不提供识别规则配置。反向代理可信列表默认仅本机回环，建议只填写实际代理 IP。仅在存在未保存修改时于页面顶部显示保存栏（显示未保存项数量、放弃更改/保存设置并支持 Ctrl/⌘+S）；离开有未保存修改的页面时会二次确认。
- **通知**：独立菜单页面（侧栏「系统」分组），展示告警通知启用状态与当前配置（Webhook 地址 / 渠道类型 / Telegram Chat ID / 同类告警冷却时间），支持编辑配置并保存立即生效与持久化、发送测试告警；同时列出支持的触发事件与通知渠道（generic / 飞书 / 企业微信 / Telegram）说明。
- **系统**：集中放置即时生效的账户与运维操作及只读信息：配置导入导出（勾选敏感项时同时导出后端 Token 与告警通知配置；导入前二次确认并预览覆盖范围，先完整校验后单事务应用，告警配置导入后立即生效，可在「通知」页查看）、管理密码修改（支持行内校验）、两步验证（TOTP 启用/关闭）、存储与数据（占用查看、分类清理与自动空间回收）与最近 20 条管理员操作记录（支持按时间倒序流式导出全部操作记录 CSV / JSON）。
- **精简展示与信息边界**：登录页只保留品牌、主题切换图标（跟随系统 / 浅色 / 深色循环）与管理员密码登录表单，不展示底部链接、版本或版权信息；登录后左侧边栏顶部显示品牌图标与名称，中间为分组导航（监控 / 服务 / 系统），底部以分隔线区隔并显示构建时注入的日期版本号；顶栏显示当前页面标题、后端状态胶囊、主题切换图标与退出登录按钮。站点名称与图标可在「设置 → 站点品牌」中自定义（图标支持 PNG/JPG/WebP/SVG/ICO/GIF/AVIF，点击或拖入品牌图标即可更换，位图自动压缩为 128×128，留空名称或图标使用内置默认 squircle 圆角图标），保存后同步更新侧栏、登录页、公网 `/` 门户与错误页、浏览器标题与 favicon，`/api/admin/me` 返回版本号、站点品牌信息与是否仍在使用默认管理密码（`usingDefaultPassword`；不返回提交号、分支或构建时间）。管理端在界面之外恢复 Simple Theme 风格的隐藏归属信息：DOM `meta`（author / copyright / source / description / version）、JSON-LD `#project-jsonld`、`body[data-*]`、`#app-version-info`、只读 `window.__SUBGATE_ATTRIBUTION__`（兼容旧名 `__SUBCONVERTER_GUARD_ATTRIBUTION__`）以及浏览器控制台归属输出（版本、版权、仓库、文档与反馈链接），不影响可见布局；这些内容仅由管理端 SPA 注入。公网 `27100` 的 `/` 保留 header、公开转换入口与内置使用说明，公网错误页只保留状态码、简短标题与返回首页按钮；公网页面不输出构建元数据、控制台归属日志或版本/归属响应头。

后台所有页面采用统一的扁平化控制台布局：桌面端为固定左侧边栏（顶部品牌图标与名称、按「监控 / 服务 / 系统」分组的导航、底部以分隔线区隔的版本信息）+ 右侧内容区（顶栏显示当前页面标题、后端状态、主题切换图标与退出登录，下方为卡片式内容）；宽度小于 `<1024px` 时侧栏隐藏，改为顶栏汉堡菜单展开抽屉导航（抽屉包含顶部品牌、导航与底部版本信息，矮屏与窄屏下保持可滚动）。响应式字号与控件尺寸按三档协调：桌面端（≥1024px）保持紧凑密度（辅助说明文字最小 11px）；平板端（640–1023px）适度放大表格、表单、按钮与标签；手机端（≤639px）统一提升可读性与触控面积（表单控件高度 40px，输入框字号 16px，按钮 36–40px，状态标签 24px，表格正文 13px，弹窗与抽屉适配窄屏）；弹窗按场景提供 420 / 560 / 720 / 860px 四档宽度并在窄屏限制在视口内，头部与底部操作区固定、内容区统一滚动，日志弹窗取消嵌套滚动和重复说明，并使用按断点隐藏次要列与自适应列宽避免表格被挤压：订阅列表在手机端仅保留「订阅 ID / 域名」「流量使用」「到期时间」三列（行内提供「详情」入口，订阅地址与操作在详情弹窗中查看），快照节点表在手机端仅保留「节点名称」「详情」两列，其余表格按关键列优先分配宽度。表格高度按行数自适应：默认最多展示 10 行，超过 10 行时才由表格内容区滚动；不足 10 行按实际行数展示且最小保留 5 行高度，空表格同样保留 5 行区域；页面内容超出视口时由主内容区整体滚动，不再强行把表格压缩到固定视口高度。主内容区、弹窗内容区、代码块与表格滚动条统一使用项目滚动条样式（共享粗细、圆角与颜色变量）；表格在行数超过 10 行或列宽超出时始终显示滚动条，不再依赖悬停才出现。各页面首次进入时先显示统一加载态，数据全部就绪后一次性展示最终内容；刷新、分页或切换筛选时保留现有内容，不回退到空数据或未配置状态。手机端订阅概览压缩为四列指标条、筛选区改为两行两列网格，日志页将导出/清空/刷新收拢为单行操作区、日志摘要按行换行完整展示，转换器卡片的标题、标签与操作按钮统一分组排布。请求日志、订阅统计、黑名单规则与操作记录列表底栏统一提供条目统计与每页条数选择（10 / 20 / 50 / 100 条，默认 10 条，偏好持久化到 `localStorage` 的 `sg_table_page_size`），切换分页或条数时筛选条件与导出范围保持不变。订阅详情弹窗的最近请求表在手机端改为短时间格式与紧凑流量格式。侧栏/抽屉底部以分隔线区隔版本区域并显示版本号胶囊，点击版本号打开版本信息弹窗，可查看当前/最新版本、检查 GHCR 镜像标签更新并打开 GitHub 仓库与镜像仓库链接；发现新版本时版本胶囊高亮并显示提示点。未修改默认管理密码时，顶栏下方会持续显示修改提醒条，点击「去修改」会跳转到系统页「管理密码」区域并滚动定位；整体保持实色表面、细描边与单一蓝色强调色，不使用毛玻璃背景采样。主题切换为顶栏图标按钮，点击按“跟随系统 → 浅色 → 深色”循环（默认跟随系统，持久化到 `localStorage` 的 `sg_theme`），支持系统配色变化与跨标签页同步，切换时按点击位置播放圆形揭示动画（尊重减少动态效果设置）。有可保存草稿的页面仅在存在未保存修改时显示保存栏，并在切换页面/退出登录或关闭页面时提示未保存修改。当前页面写入 URL hash（如 `#converters`），刷新后保持所在页面。管理后台内嵌静态资源对支持 gzip 的客户端启用 gzip 压缩（首次请求后缓存在内存中），带指纹的 JS/CSS 等资源使用一年 immutable 缓存。后台所有表单统一采用字段级校验：必填项标签左侧显示红色星号（未标注星号的字段均为选填项），校验失败时在对应字段显示红框与错误文案并自动定位到首个错误字段，仅无法映射到字段的服务端错误在表单顶部汇总提示；状态胶囊圆点统一由样式伪元素绘制，不在模板内重复放置圆点。弹窗通过 aria-labelledby 关联标题，表单控件与分页选择框具备可访问名称；亮色主题的文字与语义状态色满足 WCAG AA 对比度；日志详情以全宽代码块展示完整请求地址并支持一键复制。

### 后端 Token 规则

- 新增后端时 Token 可留空；编辑时留空表示保持现有 Token，也可点击“清除已保存 Token”。
- 接口不返回 Token 明文，只返回 `hasToken`。
- 转发 `/sub` 等转换请求时，服务端会剔除客户端自带的顶层 `token` 参数并附加该后端配置的 Token（`?token=...`），以兼容上游 subconverter 开启 `api_mode` + `api_access_token` 的鉴权；管理操作 `/readconf`、`/refreshrules`、`/flushcache` 同样携带该 Token。
- 配置 `SUBGATE_SECRET_KEY` 后使用 AES-256-GCM 加密存储；未配置时按明文存入 SQLite（沿用本地信任边界）。

---

## 7. 管理 API

管理 API 仅在管理监听端口（默认 `127.0.0.1:27101`）提供，需要登录鉴权：

- 浏览器登录后自动携带 HttpOnly `sg_session` Cookie（未勾选“保持登录”时为内存会话；勾选后为 30 天滑动续期的持久化登录凭证）；
- 脚本/监控也可使用 `Authorization: Bearer <当前管理员密码>` 请求头（未设置 `ADMIN_PASSWORD` 时默认密码为 `password`，或使用后台修改后的新密码）；
- 未登录访问受保护接口返回 `401 Unauthorized`；登录失败与 Bearer 校验失败（含 `GET /api/admin/me`）按 5 次/分钟触发 IP 限流（`429` + `Retry-After`，等待时间最多约 60 秒）；修改密码成功后其他登录会话立即失效并清空该 IP 的登录失败记录；
- 公网端口对所有 `/api/admin/*` 请求返回 404。管理端口仍建议只从受信网络访问。

| 方法 | 路径 | 说明 |
|---|---|---|
| `GET` | `/api/admin/me` | 当前登录状态与版本号（`authenticated`、`authRequired`、`expiresAt`、`usingDefaultPassword`、`version`；未登录时 `usingDefaultPassword` 恒为 `false`） |
| `POST` | `/api/admin/login` | 密码登录（body `{"password":"...","remember":true,"totp":"123456"}`，`remember` 默认 `false`；启用 TOTP 时必须提供 `totp`，否则返回 401 且响应含 `totpRequired: true`） |
| `POST` | `/api/admin/logout` | 退出登录并清除服务端会话与 Cookie |
| `PUT` | `/api/admin/password` | 修改管理员密码（需要登录，body `currentPassword` / `newPassword`；成功后其他登录会话失效并刷新当前 Cookie） |
| `GET` | `/api/admin/security/totp` | 查询两步验证是否启用（`{ "enabled": bool }`） |
| `POST` | `/api/admin/security/totp/setup` | 生成待验证的 TOTP 密钥（返回 base32 `secret` 与 `otpauthUri`，未启用前不生效） |
| `POST` | `/api/admin/security/totp/enable` | 提交 6 位验证码启用两步验证（body `{"code":"123456"}`） |
| `POST` | `/api/admin/security/totp/disable` | 关闭两步验证（body `currentPassword` 与 `code`） |
| `GET` | `/api/admin/stats?hours=24` | 概览统计（1–168 小时） |
| `GET` | `/api/admin/events` | SSE 实时日志事件 |
| `GET/DELETE` | `/api/admin/logs` | 日志分页查询 / 按 `olderThanDays` 清理或清空全部 |
| `GET` | `/api/admin/logs/export?format=csv|json` | 按筛选条件流式导出全部匹配日志（CSV 含 `node_count` 与 `request_url` 列，无 5000 条上限） |
| `GET` | `/api/admin/logs/storage` | 日志存储统计（总数、最早/最新时间、保留天数、最大条数、清理间隔、待清理数、数据库大小） |
| `GET` | `/api/admin/storage` | 存储占用总览（主库/WAL/SHM 磁盘占用、数据库逻辑大小与空闲页、各数据表条数与页占用、日志保留策略、内存结果缓存条数） |
| `POST` | `/api/admin/storage/cleanup` | 分类清理日志与缓存（body `{"targets":[...]}`，支持 `requestLogs` / `auditLogs` / `ipGeoCache` / `subscriptionSnapshots` / `responseCache`；清理后执行 `VACUUM` 并截断 WAL，不删除后端、黑名单和设置） |
| `GET` | `/api/admin/logs/{id}` | 日志详情 |
| `GET/POST` | `/api/admin/blacklist` | 列表 / 新增规则 |
| `PATCH/DELETE` | `/api/admin/blacklist/{id}` | 修改 / 删除规则 |
| `GET/PUT` | `/api/admin/settings` | 读取 / 保存防护设置 |
| `GET` | `/api/admin/backends` | 后端列表、运行状态、池摘要与路由策略 |
| `POST` | `/api/admin/backends` | 新增后端 |
| `PATCH/DELETE` | `/api/admin/backends/{id}` | 编辑 / 删除后端（至少保留 1 个） |
| `POST` | `/api/admin/backends/{id}/probe` | 立即检测节点连接 |
| `POST` | `/api/admin/backends/{id}/action` | 单后端执行 `readconf` / `refreshrules` / `flushcache` |
| `POST` | `/api/admin/backends/action` | 全部启用节点执行运维动作 |
| `GET/PUT` | `/api/admin/routing` | 读取 / 保存分配与缓存设置 |
| `GET/DELETE` | `/api/admin/cache` | 缓存统计 / 清空缓存 |
| `GET` | `/api/admin/audit?page=1&pageSize=20` | 操作记录分页 |
| `GET` | `/api/admin/audit/export?format=csv\|json` | 按时间倒序流式导出全部操作记录 |
| `GET` | `/api/admin/subscriptions?hours=720&limit=100` | 订阅统计汇总（含完整订阅地址、节点数量 `nodeCount` 与最近一次请求日志 `latestLogId`） |
| `GET` | `/api/admin/subscriptions/export?hours=720&limit=500&format=csv\|json` | 导出时间范围内的订阅汇总（含订阅地址、节点数、流量、到期与首末出现时间） |
| `GET` | `/api/admin/subscriptions/{sub_id}/snapshots?limit=50` | 指定订阅的节点快照列表（仅元数据，按 `subIds` 精确匹配） |
| `GET` | `/api/admin/subscription-snapshots?limit=50` | 最近保存的订阅快照列表（仅元数据） |
| `GET` | `/api/admin/subscription-snapshots/{id}` | 快照详情与解析出的节点列表 |
| `GET` | `/api/admin/subscription-snapshots/{id}/diff?against={baseId}` | 对比快照与上一版本（或指定基准快照）的节点差异：新增、移除、变更字段与未变数量 |
| `DELETE` | `/api/admin/subscription-snapshots/{id}` | 删除单条快照及其节点解析结果 |
| `GET` | `/api/admin/subscription-snapshots/{id}/download` | 下载解密并解压后的原始订阅响应（记录操作审计；加密快照需 `SUBGATE_SECRET_KEY`） |
| `GET` | `/api/admin/ip-geo?ips=1.1.1.1,2001:4860:4860::8888` | 批量查询 IP 归属地（IPv4/IPv6，最多 100 个，在线模式并发查询多个公共来源并加权投票，SQLite 缓存 30 天；支持在线/本地 MMDB/关闭模式） |
| `GET` | `/api/admin/config/export?includeSecrets=false` | 导出配置 JSON（默认不含 Token 与告警配置；`includeSecrets=true` 时包含后端 Token 与告警通知配置） |
| `POST` | `/api/admin/config/import` | 导入配置 JSON（按后端 URL 合并，支持分配与缓存设置、防护设置、黑名单及告警通知配置；先完成全部校验再在单个事务中应用） |
| `GET` | `/api/admin/alerts/settings` | 读取当前告警配置（是否启用、地址、类型、Chat ID、冷却时间） |
| `PUT` | `/api/admin/alerts/settings` | 保存告警配置并立即生效（持久化到数据库，Webhook 留空即关闭） |
| `POST` | `/api/admin/alerts/test` | 使用当前已保存配置发送测试告警 |
| `GET` | `/healthz` | 存活检查（公网端口与管理端口均提供） |
| `GET` | `/metrics` | Prometheus 指标（仅管理端口） |
| 兼容保留 | `/api/admin/backend/status`、`/api/admin/backend/action` | 旧版单后端接口，返回池聚合结果 |

### 请求示例

```bash
# 登录换取 HttpOnly Cookie（脚本也可直接使用 Authorization: Bearer 头）
curl -X POST http://127.0.0.1:27101/api/admin/login \
  -H "Content-Type: application/json" \
  -c cookies.txt \
  -d '{"password":"你的管理密码"}'

# 新增后端
curl -X POST http://127.0.0.1:27101/api/admin/backends \
  -H "Authorization: Bearer $ADMIN_PASSWORD" \
  -H "Content-Type: application/json" \
  -d '{"name":"备用-新加坡","url":"http://10.0.0.12:25500","token":"upstream-token","weight":2,"enabled":true}'

# 开启缓存并调整策略（未提供字段使用默认值）
curl -X PUT http://127.0.0.1:27101/api/admin/routing \
  -H "Authorization: Bearer $ADMIN_PASSWORD" \
  -H "Content-Type: application/json" \
  -d '{"strategy":"weighted_rr","maxAttempts":2,"cacheEnabled":true,"cacheTtlSec":60}'

# 单后端重载配置
curl -X POST http://127.0.0.1:27101/api/admin/backends/2/action \
  -H "Authorization: Bearer $ADMIN_PASSWORD" \
  -H "Content-Type: application/json" \
  -d '{"action":"readconf"}'

# 公网转换入口示例
curl "http://127.0.0.1:27100/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc"
```

---

## 8. 指标与告警负载

### Prometheus 指标（管理端口 `/metrics`）

公网端口不提供 `/metrics`；管理端口需要登录鉴权，请使用浏览器会话 Cookie 或 `Authorization: Bearer <ADMIN_PASSWORD>` 抓取，例如：

```bash
curl -H "Authorization: Bearer $ADMIN_PASSWORD" http://127.0.0.1:27101/metrics
```

- `subgate_build_info{version,commit,branch}`、`subgate_uptime_seconds`、`subgate_alert_configured`
- `subgate_requests_total`、`subgate_requests_allowed_total`、`subgate_requests_blocked_total`、`subgate_requests_ratelimited_total`、`subgate_requests_errors_total`
- `subgate_failover_requests_total`、`subgate_cache_hits_total`、`subgate_cache_misses_total`、`subgate_cache_coalesced_total`、`subgate_cache_stale_total`
- `subgate_cache_enabled`、`subgate_cache_entries`
- `subgate_requests_latency_ms_bucket{le="..."}`、`subgate_requests_latency_ms_sum`、`subgate_requests_latency_ms_count`（请求延迟直方图）、`subgate_empty_nodes_retries_total`（空节点自动重试次数）
- `subgate_database_logical_bytes`、`subgate_database_free_bytes`、`subgate_database_disk_bytes`、`subgate_database_wal_bytes`
- `subgate_logs_total`、`subgate_logs_expired_pending`、`subgate_logs_over_limit_pending`、`subgate_logs_retention_days`、`subgate_logs_max_rows`、`subgate_logs_oldest_timestamp_seconds`、`subgate_logs_database_bytes`
- `subgate_backends_total`、`subgate_backends_enabled`、`subgate_backends_healthy`、`subgate_backends_open_circuit`
- 按后端标签 `backend="<名称>",id="<id>"`：`subgate_backend_up`、`subgate_backend_circuit_open`、`subgate_backend_requests_total`、`subgate_backend_success_total`、`subgate_backend_failures_total`、`subgate_backend_failovers_in_total`、`subgate_backend_latency_ms`
- `subgate_converters_total`、`subgate_converters_running`；按转换器标签 `converter="<名称>",id="<id>",engine="<引擎>",driver="<驱动>"`：`subgate_converter_up`

### Webhook 负载

- `generic`：`{"event","level","title","message","timestamp","service":"subgate"}`
- `feishu`：`{"msg_type":"text","content":{"text":"[LEVEL] title\nmessage"}}`
- `wecom`：`{"msgtype":"markdown","markdown":{"content":"**title**\n> message"}}`
- `telegram`：`{"chat_id": "...","text":"[LEVEL] title\nmessage"}`

---

## 9. 数据存储与兼容迁移

日志保存策略：`request_logs` 同时受「最长保留天数」（`LOG_RETENTION_DAYS`，默认 30 天）与「最大保留条数」（`LOG_MAX_ROWS`，默认 200,000 条）约束；后台清理任务启动时立即执行一次，之后按 `CLEANUP_INTERVAL_SEC`（默认 3600 秒）运行，先删除超过保留天数的日志，再删除超出条数上限的最旧日志。当前日志总数、最早/最新时间、待清理数量、数据库占用可通过日志页 / 设置页、`GET /api/admin/logs/storage` 以及 Prometheus `subgate_logs_*` 指标查看。

存储占用与清理：后台「系统 → 存储与数据」或 `GET /api/admin/storage` 提供完整的存储占用总览，包括 SQLite 主库 / WAL / SHM 磁盘占用、数据库逻辑大小、空闲可回收页、各数据表条数与页占用（请求日志、操作记录、IP 归属地缓存、黑名单、后端、设置、记住登录令牌）以及内存结果缓存条数。`POST /api/admin/storage/cleanup` 可按类别清理 `requestLogs`、`auditLogs`、`ipGeoCache` 与 `responseCache`，清理后执行 `VACUUM` 并截断 WAL 以释放磁盘空间；后端、黑名单规则和系统设置不会被删除。清空 `auditLogs` 时，本次清理操作本身仍会写入一条新的操作记录。通过 `DELETE /api/admin/logs` 清空日志后同样会执行 `VACUUM` 并记录操作审计。

订阅快照保存策略：`subscription_snapshots` 与 `subscription_nodes` 同时受「最长保留天数」（`SNAPSHOT_RETENTION_DAYS`，默认 30 天）、「最大保留条数」（`SNAPSHOT_MAX_COUNT`，默认 1000 条）与「总容量上限」（`SNAPSHOT_MAX_TOTAL_MB`，默认 200 MB，按压缩后 `stored_bytes` 计算）约束；后台清理任务先删除超过保留天数的快照，再按最近出现时间删除超出条数或容量上限的最旧快照（至少保留最新一条）。原始响应经 gzip 压缩存储，配置 `SUBGATE_SECRET_KEY` 时额外 AES-256-GCM 加密；未配置密钥时与后端 Token 一样按本地明文边界存储。每个响应原文上限 4 MiB，超过时跳过快照保存但请求日志照常记录。

SQLite 表：

- `request_logs`：请求日志；自动迁移新增 `backend_id`、`backend_name`、`attempt_count`、`failover`、`attempts_json`、`cache_status`、`response_kind`、`node_count` 列及后端索引。`node_count` 记录可识别订阅响应中的节点数量，旧日志为空。旧库中的 `route_rule` / `route_reason` 列不再使用，可保留忽略。
- `backends`：后端配置（`url` 唯一；旧库中的 `engine` / `capabilities_json` 列不再使用，可保留忽略）。
- `blacklist`：黑名单规则。
- `settings`：防护设置 key-value 与 `routing` 分配/缓存策略 JSON（旧版 `capabilityFilterEnabled` / `rules` 字段会被忽略）。
- `admin_audit`：管理员操作记录。
- `ip_geo`：IP 归属地缓存（有效期 30 天，在线结果以 `consensus:<支持来源>` 标识加权投票结果；旧版单来源在线缓存 `ipinfo` / `ip2location` / `ipwhois` / `ip.sb` / `geojs` 会在首次查询时自动刷新，全部来源失败时回退旧值；清理 `ipGeoCache` 会清空该表与内存失败缓存）。
- `subscription_snapshots`：订阅响应快照（元数据、压缩/可选加密的原文 BLOB、解析状态与去重计数，`UNIQUE(sub_key, sha256)`）。
- `subscription_nodes`：解析出的节点列表（外键关联 `subscription_snapshots(id)` 并级联删除）。
- `admin_remember_tokens`：记住登录令牌哈希与过期时间（受保护，不在存储清理范围内）。

兼容性：

- 首次启动后端列表为空，不再从环境变量创建默认后端；请在后台「后端」页添加后端，或通过「转换器」页安装托管转换器；删除后端时至少保留 1 个。
- 旧日志字段缺失时默认 `attempt_count=1`、`failover=false`、`attempts=[]`。
- 旧版 `/api/admin/backend/status` 与 `/api/admin/backend/action` 仍返回兼容结构。
- 旧版本数据库中的 `admin_sessions` 表已不再使用，可忽略或手动删除。
- `settings` 表中的管理员密码哈希已升级为 `argon2id$<salt>$<hash>` 格式（旧 `salt:sha256hex` 仍可验证并在登录成功后自动重写）；两步验证密钥保存在 `adminTotpSecret`（设置 `SUBGATE_SECRET_KEY` 时加密存储），CLI 重置管理员密码会同时删除该设置。
- 本地 IP 归属地数据库文件不写入 SQLite，由管理员自行放置（如 `/data/GeoLite2-City.mmdb`）；`ip_geo` 表仅保存查询缓存。
- 配置导入时：后端按 URL 合并（未提供 Token 时保留原有 Token，未出现在导入中的后端会被删除）；策略与防护设置覆盖为导入值；黑名单按 `(type, pattern)` 合并。

---

## 10. 转换器托管与 subconverter 接口适配

### 10.1 托管转换器（仅 Docker）

后台「转换器」页提供统一入口，旧的「后端」页仍保留手动添加外部后端的能力（`source=manual`）。目前自部署转换器仅支持 `subconverter` 引擎和 Docker 安装方式，不再支持外部自定义适配器协议或本地受管进程 / 二进制模式。

- **转换器目录**：仅内置 `subconverter` 引擎（容器端口 25500）与官方镜像仓库 `tindy2013/subconverter`；安装弹窗先选择转换器，再选择镜像；镜像选项仅提供「最新版（`latest`）」与「自定义镜像 / 标签」两项，默认选择最新版（固定跟随官方 `tindy2013/subconverter:latest` 标签，自动使用官方当前最新构建）。自定义输入可填官方标签（自动补全为官方地址）或带镜像仓库前缀的官方镜像地址，其他镜像仓库会被前后端共同拒绝，避免把非 subconverter 镜像误当成所选转换器；不再提供单独的快速安装卡片。安装弹窗按编号分区展示（1 转换器与镜像、2 实例与端口、3 网络与容器、4 挂载目录、5 DNS 与 Hosts、6 环境变量与自动更新），字段标签与分区标题使用不同颜色层级；表单不预填挂载目录、端口映射、网络、容器 IP、重启策略、端口协议或示例环境变量等默认值，未指定项通过分区提示明确声明 Docker 默认行为。系统会保留手动添加的外部后端，托管实例不会替换它们。实例名称由用户自定义并原样使用：例如填写 `abc`，Docker 容器名称与托管后端名称均为 `abc`（不拼接前缀、ID 或随机后缀）；名称需以字母或数字开头，仅允许字母、数字、`-`、`_`，长度 2–40 个字符，且不能与宿主机已有 Docker 容器重名。升级前已创建的实例会在服务启动及后续启动、重建时尽量把旧容器名与 `转换器:<名称>` 托管后端名迁移为用户自定义名称；目标容器名被宿主机其他容器占用时不会强行改名，后续手动启动或重建会返回明确的名称冲突提示。
- **Docker 驱动**：通过 Docker Engine API 创建并管理带 `subgate.managed=true` 标签的容器。支持直接连接本机 Docker socket（`unix:///var/run/docker.sock`，Windows 为 `npipe:////./pipe/docker_engine`）、`tcp://`、`http(s)://`（受限 `docker-socket-proxy`）。**只需要把宿主机 `/var/run/docker.sock` 以读写（rw）权限挂载到容器内同一路径**，程序会自动检测并连接（优先于手动保存值与环境变量），默认容器网络自动识别，后台不再要求填写连接地址或默认网络。Docker 挂载只有读写（rw）和只读（ro），没有只写；直连必须使用读写，只读无法限制 Docker API 写入。仅当未挂载本机 socket（远程 Docker 或 `docker-socket-proxy` 加固层）时，才通过环境变量 `DOCKER_API_URL` / `DOCKER_HOST` 提供回退地址（兼容 API 仍支持 `PUT /api/admin/converters/settings` 保存手动地址，优先级低于已挂载的本机 socket）。`DOCKER_NETWORK` 仅作为高级回退，留空时尝试读取 subgate 自身容器网络（无法识别回退 `bridge`）；托管容器通过容器 IP 直连，内部探测使用绕过系统代理的直连客户端。网络列表接口会自动对每个网络补查详情，兼容 Docker 29+ 列表省略容器信息的行为，确保已占用 IP 信息完整返回。
- **Docker 连接门禁**：尚未配置 Docker 或连接检测失败时，「转换器」页仅展示连接引导（当前状态、自动检测结果、错误信息、重新检测与挂载说明），不展示单独的 Docker 连接卡片、托管实例列表、实例操作与权重建议；连接成功后展示完整页面与 Docker 连接信息。挂载引导会明确标注宿主机与容器内路径均为 `/var/run/docker.sock`、权限选择读写（rw），并说明只读（ro）不能限制 Docker API 写入、只写模式不存在。
- **Docker 容器自定义配置**（聚焦转换器托管场景）：安装时或实例卡片「容器配置」中可设置：
  - `network`：从 Docker 网络列表选择实例挂载网络，留空自动识别当前容器网络（全局默认始终自动，不再提供默认网络设置项）；不支持 `host` / `none`（实例需要容器 IP 直连健康检查与后端流量）。网络接口会额外返回 IPv4 子网、网关与已占用 IP（`details`），供安装弹窗选择与校验。
  - `ipAddress`：可选的容器 IPv4 静态地址；安装弹窗不预设网络与容器 IP，也不提供随机生成，留空由 Docker 自动分配；如需静态地址请由用户自行填写。Docker 默认 `bridge` 网络不支持固定容器 IP，前端会提示留空。后端按网络子网、网络/广播地址与网关校验，并在容器创建请求中使用 `IPAMConfig.IPv4Address`。
  - `mounts`：最多 16 条 bind 挂载或 Docker 命名卷 `{source, target, readOnly}`；默认不添加任何挂载（未指定即不挂载），容器内路径必须为以 `/` 开头的绝对路径且不能重复。
  - `ports`：最多 32 条端口声明/映射 `{hostIp, hostPort, containerPort, protocol}`；每条都会写入 `ExposedPorts` 声明容器端口，只有用户明确填写 `hostPort` 时才生成 `PortBindings` 宿主机映射；`hostPort` 留空时不映射宿主机端口，也不会由 Docker 自动分配随机端口；`hostIp` 仅用于显式映射并同时支持 IPv4 与 IPv6（填写 `hostIp` 时必须同时填写 `hostPort`）；`protocol` 支持 `tcp`/`udp`，留空时按 `tcp` 处理（不保存默认协议值）；容器主端口始终声明暴露，安装弹窗隐藏端口区域，安装后可在「容器配置」自行声明或映射。
  - `dns`（最多 8 个 IPv4/IPv6）、`extraHosts`（最多 16 条 `host=ip`，IP 支持 IPv6 或 `host-gateway`）、`restartPolicy`（`no` / `on-failure` / `always` / `unless-stopped`，未指定时不保存值，创建容器时由 Docker 按默认 `no` 处理，即不自动重启）以及环境变量（每行 `KEY=VALUE`，最多 32 个，仅用于 Docker 容器）。
  - 配置保存在 `converter_instances.docker_config_json`；安装、自动更新、回滚、停止后重新启动都会沿用。运行中的实例通过「容器配置」保存（`PATCH /api/admin/converters/{id}` 的 `dockerConfig`）会重建容器并切换托管后端，新容器健康检查或切换失败时清理新容器并恢复旧容器；停止状态的实例修改配置会移除旧容器，下次启动按新配置重建。
  - 若实例配置了固定宿主机端口映射或固定容器 IP，重建/更新/回滚时会先停止旧容器以避免端口/IP 占用冲突，因此会出现短暂中断；端口冲突或 IP 校验失败导致启动失败时自动恢复旧容器。
  - 为保持 Docker API 最小权限，不提供 privileged、capabilities、device/GPU、host PID、自定义 Docker socket 等宿主机特权选项；以上功能仅依赖 `containers` / `networks` 等容器管理与网络查询接口（直接连接本机 socket 或受限 `docker-socket-proxy` 均可，代理模式无需新增放行项）。
- **仅 Docker 安装**：安装对话框固定为 Docker 容器方式，按编号分区展示「1 转换器与镜像 → 2 实例与端口 → 3 网络与容器 → 4 挂载目录（端口声明与映射仅在需要时显示）→ 5 DNS 与 Hosts → 6 环境变量与自动更新」；端口默认只声明容器端口，只有用户显式填写宿主机 IP 与端口时才映射，不自动分配随机端口；挂载只有用户显式填写源路径与容器内路径后才生效，不自动创建匿名卷或随机宿主机路径；未指定字段不预填默认值，并在界面声明 Docker 默认行为。`POST /api/admin/converters` 校验所选转换器的官方镜像仓库（纯标签自动补全）并对 `driver=process` 返回 400；实例端口需为 1–65535（0 会被拒绝），静态 IP 在创建记录前按网络子网/网关预校验，无效时直接返回 400。升级前遗留的进程模式实例会在启动时标记为不可用并禁用其托管后端，仅允许在页面卸载后改用 Docker 重新安装（旧数据库列保留忽略）。
- **生命周期**：安装后自动启动并探测健康（`GET /version`）；支持启动、停止、重启、删除（卸载同时删除托管后端）、查看容器日志。
- **操作状态与实时日志**：安装、卸载、启动/停止/重启、检查更新、更新、回滚、修改容器配置与自动更新扫描均作为操作任务执行；后台在请求参数带 `?async=1` 时立即返回 `202 { task }`，任务记录状态（queued / running / success / error）、当前阶段、耗时与带时间戳的日志（内存保留最近 40 条任务、每条最多 500 行，服务重启后清空）。拉取镜像时按 Docker 逐层进度流式解析（按 10% 进度节流避免刷屏），并记录镜像检查、容器创建与启动、健康检查、托管后端登记、旧容器清理等步骤。页面右上角「操作记录」打开任务控制台：左侧为最近操作列表，右侧显示阶段与实时日志，支持自动滚动和复制日志；安装或执行实例操作后自动打开控制台并聚焦新任务，关闭后任务仍在后台继续执行，页头活动横幅与实例卡片会显示当前阶段并提供「查看日志」入口。实例卡片的「容器日志」用于查看容器 stdout / stderr 最近 300 行。
- **更新与回滚**：
  - 先解析远端镜像摘要（优先 Docker Engine `/distribution/{image}/json`，失败时回退镜像仓库匿名 v2 接口），需要时拉取新镜像；采用蓝绿流程：先将旧容器临时重命名为 `<名称>-previous-<后缀>` 以释放用户自定义名称，再创建并启动同名新容器 → 健康检查 → 切换托管后端地址并清空缓存 → 删除旧容器；任一步失败都会清理新容器、恢复旧容器原名并保留旧实例继续运行。任何一步失败都会清理新容器、保留旧实例继续运行。成功后保留上一版本镜像 ID，可一键回滚。
  - 自动更新：每个实例可开启 `autoUpdate` 与 `updateIntervalSec`（60–86400 秒）；后台任务按 `CONVERTER_AUTO_UPDATE_CHECK_SEC`（默认 60 秒）扫描到期实例执行更新。也可在页面点击「检查自动更新」或调用 `POST /api/admin/converters/auto-update/run`。
  - 托管后端受保护：在后端页不能修改托管后端的地址、Token，也不能直接删除，需在「转换器」页卸载实例；编辑托管后端时只提交权重、启停、超时与标签，自定义标签会在转换器更新/重建同步时保留。
  - 添加后端关联转换器：后端页「添加后端」默认提供「关联已部署转换器」，选择实例后自动展示并复用其实时地址与 Token；已经自动登记为托管后端的实例会直接提供「编辑该托管后端」，无需重复填写任何字段，也不会创建重复后端。仅当实例未登记（旧数据或异常解除关联）时调用 `POST /api/admin/converters/{id}/bind-backend`，服务端按实例当前运行地址重建并绑定托管后端；实例未运行时返回明确错误。仍可切换「手动填写外部后端」添加外部 subconverter 后端。

安全提示：Docker 连接拥有宿主机容器管理权限（挂载本机 `/var/run/docker.sock` 等同宿主机 root 权限），请仅在可信环境使用，严禁将 Docker API/代理端口暴露到公网；如需降低权限可改用受限 `docker-socket-proxy`（`docker-compose.managed.yml`）。自动更新会替换运行中的转换器容器，建议对关键环境先在测试实例验证上游镜像。

### 10.2 对外接口与内置适配

- 对外监听仅透出 subconverter 兼容接口（`/sub`、`/convert` 等，仅允许 `GET`/`HEAD`）、`/version` 与 `/healthz`；不对外提供自定义适配器协议、路由规则/路由模拟或能力画像接口。
- 适配逻辑内置于本项目（真实客户端 IP 与请求头处理、Token 注入、User-Agent 处理、空节点自动重试、订阅响应识别、后端选择与失败切换、结果缓存等）；后续如需支持其他转换引擎，将在项目内部新增对应内置适配层扩展，保持对外接口兼容。
- 旧版配置或请求中的 `engine`、`capabilities`、`capabilityFilterEnabled`、`rules` 等字段会被忽略；`POST /api/admin/backends/{id}/capabilities/probe` 与 `POST /api/admin/routing/simulate` 已下线（返回 404），请求日志不再记录 `routeRule` / `routeReason`。

### 10.3 指标权重建议

`GET /api/admin/backends/weight-suggestions` 基于运行指标计算建议权重：成功率越高、EWMA 延迟越低得分越高；熔断或离线后端降权；请求数不足 5 的后端保持当前权重。结果包含每项当前/建议权重、请求数、成功率、延迟与理由说明，以及“不会自动修改”的提示。后台「转换器 → 权重建议」可一键应用单项建议（实际调用后端更新接口修改权重）。

### 10.4 新增管理 API 与配置

- `GET /api/admin/version/check`：检查 GHCR 公共镜像日期版本标签并返回当前/最新版本、是否有更新与仓库地址
- `GET /api/admin/converters/catalog`：转换器目录（仅 subconverter，驱动仅 `docker`；仅含最新版镜像选项与仓库限制）、默认配置与安全警告
- `GET /api/admin/converters` / `POST /api/admin/converters`：实例列表 / 安装（仅支持 `engine=subconverter` 与 `driver=docker`，其他引擎或进程驱动返回 400）
- `PATCH /api/admin/converters/{id}` / `DELETE /api/admin/converters/{id}`：修改自动更新配置或 Docker 容器配置（`dockerConfig`，运行中实例会重建容器）/ 卸载（遗留进程模式实例仅允许卸载）
- `POST /api/admin/converters/{id}/start|stop|restart|check-update|update|rollback`；`GET /api/admin/converters/{id}/logs?tail=200`（容器日志）；上述操作以及 `POST /api/admin/converters`、`DELETE /api/admin/converters/{id}`、带 `dockerConfig` 的 `PATCH /api/admin/converters/{id}`、`POST /api/admin/converters/auto-update/run` 均支持 `?async=1` 返回任务并后台执行（不带参数时保持同步响应）
- `GET /api/admin/converters/tasks` / `GET /api/admin/converters/tasks/{task_id}`：查询最近操作任务摘要/数量与单个任务的阶段、状态和日志
- `POST /api/admin/converters/auto-update/run`：立即执行一次到期自动更新扫描
- `POST /api/admin/converters/{id}/bind-backend`：将已部署转换器关联为托管后端（自动复用运行地址与 Token；已关联时幂等返回，可附带 `weight` / `enabled` / `drain` / `timeoutMs` / `tags` 覆盖项）
- `GET /api/admin/converters/settings` / `PUT /api/admin/converters/settings` / `POST /api/admin/converters/settings/test`：Docker 连接信息（含 `dockerApiUrlSource` 来源与 `detectedDockerApiUrl` 自动检测结果）、兼容的手动设置接口与连通性测试
- `GET /api/admin/converters/docker/networks`：列出 Docker 网络供实例挂载网络选择
- `GET /api/admin/converters/settings` 返回当前连接地址、来源与自动检测结果（默认容器网络自动识别）；`converter_instances` 表保存实例与 `docker_config_json` 容器高级配置（旧库启动时自动补列）
- `GET /api/admin/backends/weight-suggestions`
- 环境变量：`DOCKER_API_URL`（兼容标准 `DOCKER_HOST`；支持 `unix://`、`npipe://`、`tcp://`、`http(s)://`；仅在未挂载本机 `/var/run/docker.sock` 时作为回退）、`DOCKER_NETWORK`、`CONVERTER_AUTO_UPDATE_CHECK_SEC`；连接地址优先级为已挂载的本机 socket > 手动保存值 > `DOCKER_API_URL` > `DOCKER_HOST`，默认容器网络自动识别。托管转换器仅使用 Docker 驱动，`CONVERTERS_DIR` 不再提供配置。数据库新增 `converter_instances` 表，`backends` 表新增 `source`（旧版 `engine` / `capabilities_json` 与 `request_logs.route_rule` / `route_reason` 列不再使用，旧库可保留忽略）。

---

## 11. 注意事项与已知限制

1. **管理端口隔离与登录**：管理后台、管理 API 与 `/metrics` 需要管理员密码登录（HttpOnly 会话 Cookie；脚本可用 Bearer 头）；未配置 `ADMIN_PASSWORD` 时 release/Docker 默认管理密码为 `password`，启动日志与后台会提醒修改，首次登录后请立即在「系统 → 管理密码」修改（修改后以加盐哈希持久化到数据库）。管理端口默认只监听 `127.0.0.1:27101`；修改 `ADMIN_HOST`、做端口映射或反向代理时，仍应确保只有受信网络可达管理端口，切勿通过公网反向代理暴露 27101；公网只需发布 `PORT`。如前方有 Nginx / Cloudflare / Caddy 反向代理，请在后台「设置 → 访问防护 → 反向代理 IP 透传」开启并仅填写实际代理 IP/CIDR（默认可信代理只有 `127.0.0.1,::1`；不要填写整段私网，除非你信任该网段内所有主机都不会伪造 `X-Forwarded-For` / `CF-Connecting-IP`），同时确保代理层清理/覆盖客户端传入的转发头。Compose 默认将转换入口发布到 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}`、管理端口仅映射到宿主机回环 `127.0.0.1:${ADMIN_PORT:-27101}`（如仅通过反向代理/Docker 内网访问可删除 `ports` 段），远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server` 后访问 `http://127.0.0.1:27101/admin/`。
2. **后端同构**：同一后端池内的 subconverter 应使用一致的配置、规则集与外部网络可达性；不同配置的后端建议使用“固定后端”方式或独立实例。
3. **缓存仅内存**：进程重启即清空；订阅结果可能包含节点凭据，因此默认不落盘、默认关闭。
4. **Token 主密钥**：设置 `SUBGATE_SECRET_KEY` 后请妥善保存；更换或丢失密钥会导致已加密 Token 无法解密，需要重新填写。
5. **非幂等请求**：POST 等非 GET/HEAD 请求不会进行失败切换重试。
6. **整包缓冲**：为支持自动切换，网关会先完整接收后端返回内容再发回；如遇超大响应，可在后端与网络层限制，缓存侧可设置 `cacheMaxBodyBytes`。
7. **告警外部送达**：Webhook 需要目标平台可达且凭据正确；可在后台通过“发送测试告警”验证连通性。
8. **多实例部署**：当前运行状态（限流计数、自动暂停、缓存、节点分配状态、待验证 TOTP 密钥）保存在单进程内存，数据库为单机文件；如需多实例部署，需要额外的共享状态和固定入口设计。日志导出为流式响应但会占用一次数据库连接读取；本地 MMDB 路径需在容器内可见并挂载到 `/data`；IP 归属地结果依赖本地库或第三方接口精度与可达性（公网查询采用多来源加权投票以降低单一来源误差）。
9. **订阅快照**：快照原文包含节点服务器、端口、UUID、密码等敏感配置，仅在管理端口登录后可查看和下载，下载操作会写入审计记录；建议配置 `SUBGATE_SECRET_KEY` 并限制数据库文件与备份的访问范围，更换或丢失密钥会导致旧加密快照无法解密。仅保存经过 subgate 的已确认订阅响应；解析覆盖常见订阅格式，少数自定义格式或外部 `proxy-providers` 可能无法解析出节点，但原始快照仍会保留并可下载。
