# Subgate

**Subgate** 是一个独立设计并实现的订阅转换防护网关与运维控制台，提供请求审计、黑名单与访问控制、多后端池管理、订阅快照、告警和 Docker 转换器托管，并内置 Vue 3 管理后台。项目对外兼容 subconverter 协议的公开接口，可对接兼容的转换器后端（当前内置支持 subconverter 引擎的 Docker 托管）。

> **项目定位**：Subgate 是从零独立设计并实现的完整项目，并非任何现有管理面板、订阅转换网关或前端模板的衍生版本；文档中提及 subconverter 仅指可对接的兼容转换器协议与引擎镜像，属于互操作说明。

- **后端**：**Rust**（`axum` + `tokio` + `reqwest` + `rusqlite bundled` + `rust-embed`）
- **前端**：**Vue 3 + TypeScript + Vite + Tailwind CSS v4 + Element Plus**（表格、表单、弹窗、导航等组件统一使用 Element Plus，使用 Bun 安装依赖与构建，**编译期直接嵌入单个 Rust 二进制**）
- **运行形态**：单个静态二进制文件 + 极小 Alpine Docker 镜像，零 GC 开销，无外部数据库依赖
- **镜像发布**：GitHub Actions 自动构建并发布 `linux/arm64` Docker 镜像到 `ghcr.io/geekmus/subgate`
- **双端口隔离**：对外转换入口与内部管理后台分别监听不同端口；公网端口不暴露任何管理页面、管理 API 或指标

```text
公网客户端 / 用户
   │  兼容公开接口（/sub、/version 等）与 /healthz
   ▼
[ subgate public :27100 ]  (HOST:PORT)
   ├─ subconverter 兼容公开接口（/sub、/version、/getprofile、/convert 等，含 CORS 预检）
   ├─ 识别真实客户端 IP（支持可信代理与 IP 网段）
   ├─ 识别订阅地址、域名和订阅 ID
   ├─ 黑名单拦截与请求频率限制（IP、IP 网段、域名、订阅地址、订阅 ID、客户端标识）
   ├─ 请求日志保存到本地 SQLite 数据库，并实时推送到后台
   ├─ 屏蔽 /readconf /updateconf /refreshrules /flushcache（403）
   └─ /admin、/api/admin/*、/metrics、/ 等管理路径一律 404
   │
   ▼
[ tindy2013/subconverter :25500 ]（仅内网可达）

内网运维 / 管理员
   │  管理员密码登录（随机初始密码 / 后台可改 / ADMIN_PASSWORD 可选），仅限受信网络访问
   ▼
[ subgate admin :27101 ]  (ADMIN_HOST:ADMIN_PORT，默认 127.0.0.1)
   ├─ 内嵌 Vue 3 管理后台 /admin/（登录页仅输入管理密码）
   ├─ /api/admin/*、/metrics、/healthz（管理 API 与指标需登录）
   ├─ /admin 与 / 重定向到 /admin/（可配置）
   └─ 与公网监听共享同一进程、数据库、后端节点与缓存
```

## 核心功能

- **上游请求头兼容**：转发到上游 subconverter 时，将浏览器类 User-Agent（`Mozilla/...`）固定替换为 Clash Verge Rev 最新版 UA（`clash-verge/v2.6.0`，兼容 `target=auto` 且避免订阅源站拒绝浏览器 UA 导致 `No nodes were found!`）；FlClash / Clash 等客户端 UA 原样透传。
- **空订阅自动重试**：上游 subconverter 返回 `400 No nodes were found!`（常见于源站临时拦截或 Cloudflare 挑战）时，GET/HEAD 请求会自动重试最多 3 次，并在请求日志记录每次尝试。
- **IP 归属地**：请求日志列表/详情、概览高频 IP 与操作记录展示 IP 归属地（国家/地区/城市/运营商/ASN），支持 IPv4 与 IPv6；内网、回环、链路本地等地址本地标注，公网地址优先使用 ipwho.is 中文结果（依次回退 ip2location.io、ipinfo.io、ip.sb、geojs），结果写入 SQLite 缓存 30 天。可在后台「设置 → IP 归属地」选择查询模式（在线 / 本地优先 / 仅本地 MMDB / 关闭）并配置 MaxMind `.mmdb` 路径（`GEO_MODE`、`GEO_LOCAL_DB_PATH` 为初始默认值）；本地数据库支持 IPv4/IPv6 并离线返回，关闭外部查询后仅显示缓存与内网/回环标注。
- **请求日志**
  - 记录真实客户端 IP、客户端标识（User-Agent）、转换格式（`target`）、远程配置（`config`）、状态码、耗时与返回大小
  - 根据后端返回的响应头（`Subscription-UserInfo` / `Profile-Update-Interval`）与内容（Clash、Surge、Quantumult X、sing-box、V2Ray、SSD、节点链接等）判断是否为订阅响应，并在日志详情标记
  - 仅在后端返回可识别的订阅配置时确认订阅身份，随后自动解码并按 `|` 拆分请求中的订阅地址、提取来源域名、订阅 ID / Token（兼容 `/getprofile?name=`）与流量信息（上传、下载、总量、到期时间），无需配置参数名或正则
  - 非订阅响应、被拦截或失败的请求不写入订阅地址、域名、订阅 ID 与流量信息（原始查询参数保留在日志中用于排错），订阅统计与概览排行只统计已确认的订阅响应
  - 支持实时更新、多条件搜索（含后端名称与错误信息）、按后端与时间范围（近 1 小时 / 24 小时 / 7 天 / 30 天）筛选、详情查看，以及按当前筛选条件流式导出全部匹配日志（CSV / JSON，不再限制 5000 条）
  - 订阅详情：从后端返回的订阅配置中提取节点数量（支持 Clash / Surge / Quantumult X、sing-box / V2Ray JSON 与明文/Base64 节点链接，无法识别格式时为空），写入请求日志与订阅汇总；订阅页显示最近节点数，点击任意订阅行弹出订阅摘要（请求次数、节点数、流量、到期、首次出现）与最近一次请求的完整详情（后端返回的流量头、节点数、后端节点、尝试过程、订阅地址/域名、远程配置等）；订阅详情同时展示节点数与流量使用趋势图和最近 50 条请求列表，可点击历史记录切换查看
  - 日志自动清理：按保留天数（`LOG_RETENTION_DAYS`，默认 30 天）与最大条数（`LOG_MAX_ROWS`，默认 200,000 条）清理，日志页与设置页会显示当前日志总数、最早/最新时间、保留上限和数据库占用；完整的数据库/缓存占用与清理入口位于「系统 → 存储与数据」
- **订阅快照与下载**
  - 每次收到被确认为订阅的后端响应时自动保存原始响应快照（单个响应上限 4 MiB；相同内容按订阅去重并累计出现次数），并解析节点列表（Clash YAML、sing-box / V2Ray JSON、Surge / Quantumult X、明文/Base64 节点 URI），无法解析或部分解析失败时仍保留原始响应
  - 快照使用 gzip 压缩存储；配置 `SUBGATE_SECRET_KEY` 时额外使用 AES-256-GCM 加密；默认保留 30 天 / 1000 条 / 200 MB，可在「设置 → 订阅快照」调整或关闭
  - 订阅详情弹窗新增「订阅快照」区块：切换历史快照、查看节点名称 / 协议 / 服务器 / 端口与原始配置详情，可下载与上游返回一致的原始响应（`/api/admin/subscription-snapshots/{id}/download`），也可二次确认后删除单条快照
  - 快照版本对比：自动对比当前快照与同一订阅的上一版本，标出新增、移除与变更节点（名称 / 协议 / 服务器 / 端口 / 配置变化）；订阅详情可选择任意历史快照作为对比基准（接口 `/api/admin/subscription-snapshots/{id}/diff?against={baseId}`）；配置告警 Webhook 后，新快照检测到节点新增 / 移除 / 变更会自动发送一次警告通知（按订阅哈希去重）
- **存储与数据清理**
  - 后台「系统 → 存储与数据」展示 SQLite 主库 / WAL / SHM 磁盘占用、数据库逻辑大小、空闲可回收页、各数据表条数与页占用（请求日志、操作记录、IP 归属地缓存、订阅快照、订阅节点解析、黑名单、后端节点、设置、记住登录令牌）以及内存响应缓存条数
  - 支持按类别清空请求日志、操作记录、IP 归属地缓存、订阅快照与内存响应缓存，或一键清理全部日志与缓存；清理后执行 `VACUUM` 并截断 WAL 回收磁盘空间，不会删除后端节点、黑名单规则和系统设置；清空操作记录时本次清理操作本身仍会保留一条安全审计记录
  - 管理接口：`GET /api/admin/storage`、`POST /api/admin/storage/cleanup`（`targets` 支持 `requestLogs` / `auditLogs` / `ipGeoCache` / `subscriptionSnapshots` / `responseCache`）
- **黑名单与防护**
  - 支持 6 类规则：**IP、IP 网段、域名（含子域名）、订阅地址、订阅 ID、客户端标识（User-Agent）**
  - 支持永久或临时拉黑（到期自动解除），修改后立即生效
  - 日志列表 / 详情 / 概览排行均支持一键拉黑
  - 内置按时间段的请求频率限制（超出返回 `429`）与可选的自动封禁
- **管理安全增强**：管理员密码使用 Argon2id 加盐哈希（旧 SHA-256 哈希在成功登录时自动升级）；支持可选 TOTP 两步验证（6 位动态码，登录需密码 + 动态码，后台可关闭，重置密码 CLI 同时关闭两步验证）；Bearer 认证失败同样纳入登录失败限速；可信代理默认仅 `127.0.0.1,::1`，避免整段私网伪造客户端 IP。
- **双端口隔离与安全边界**
  - 对外监听仅提供 subconverter 兼容公开只读接口（`/sub`、`/convert` 等，仅允许 `GET`/`HEAD`）、`/version` 与 `/healthz`，响应带 `Access-Control-Allow-Origin: *` 并支持 `OPTIONS` 预检；其中 `/version` 由网关本地生成，不访问上游，版本号采用日期格式（如 `2026.12.19` / `2026.12.19+dev`），提供者名称可在后台「设置 → 公开 /version 标识」中配置；公网 `/` 提供公开入口页（顶部 header 仅含左侧图标与项目名、右侧主题切换；中间展示公开转换入口与复制按钮，并内置简洁使用说明：如何拼接 `/sub` URL、常用参数与可复制示例；不展示仓库地址、底部链接、构建信息、额外接口入口与管理入口），浏览器访问公网 403/404 时返回极简错误页；`/healthz` 仅返回 `{"ok":true}`，所有公网响应不暴露构建信息、内部地址或错误细节。管理页面、`/api/admin/*`、`/metrics`、`/get`、`/getlocal`、`/version.json`、`/humans.txt` 等返回 404
  - `/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 在公网端口返回 403，仅管理员通过后台逐节点触发
  - 管理监听默认绑定 `127.0.0.1:27101`，管理后台、管理 API 与 `/metrics` 需要管理员密码登录（HttpOnly 会话 Cookie、登录与 Bearer 认证失败限速；密码使用 Argon2id 加盐哈希，支持可选 TOTP 两步验证）；登录页支持“保持登录（30 天免登录）”，仅持久化随机凭证哈希并支持每次访问自动续期 30 天；未设置 `ADMIN_PASSWORD` 时启动会自动生成随机初始密码并输出到日志，登录后可在后台「系统」页修改管理密码，修改后的密码以 Argon2id 加盐哈希保存在数据库并优先于环境变量；仍建议仅在内网访问
- **多 subconverter 后端节点**
  - 后台「后端」页可添加、编辑或删除多个 subconverter 节点，修改后立即生效，无需重启；首次启动后端列表为空，不会自动创建默认后端（可在「后端」页添加节点，或在「转换器」页通过 Docker 安装托管转换器）
  - 每个节点可单独设置 Token（设置 `SUBGATE_SECRET_KEY` 后会加密保存到数据库，页面不会显示已保存的内容）
  - 分配方式：按权重轮流分配（默认）、优先选最快的节点、按订阅 ID / 订阅地址 / 客户端 IP 固定使用同一节点；支持让一定比例的订阅优先试用指定节点，以及手动暂停某个节点接新请求
  - 自动切换：在总等待时间内，根据错误类型自动切换节点（连接错误、超时、5xx、429 会重试，4xx 不重试），最多尝试次数可配置
  - 健康检测与自动暂停：记录连续失败次数并定时访问 `/version` 检测节点是否可用；连续失败达到设定次数后自动暂停，等待一段时间后放行一次试探请求，成功即恢复；全部节点都暂停时仍允许一次试探
  - 结果缓存：只在内存中缓存成功的转换结果（有效期、最多条数、单条最大体积可配置）；相同请求同时到达时只请求一次后端；全部后端出错时可返回上次成功的结果
  - 运行记录：日志记录实际使用的后端、每次尝试过程、自动切换与缓存使用情况；订阅统计汇总请求次数、流量、到期时间与完整订阅地址，支持按状态（7 天内到期 / 已过期 / 流量紧张）筛选与按最近出现、到期时间、流量使用、请求次数排序，支持一键复制订阅 ID / 地址、按地址搜索、导出当前时间范围订阅汇总 CSV / JSON 以及直接拉黑订阅 ID 或订阅地址；配置 Webhook 后订阅 7 天内到期、已过期、流量达到 80% 或用尽会自动告警（按订阅哈希与状态档位去重，消息中订阅标识脱敏）
  - 运维功能：可逐节点或全部重新加载配置、刷新规则、清除缓存；提供 Prometheus `/metrics`（仅管理端口，含请求延迟直方图、空节点重试次数、转换器运行状态与数据库占用指标）、操作记录（支持流式导出 CSV / JSON）、配置导入导出（先完整校验后单事务应用，勾选敏感项时可同时迁移后端 Token 与告警通知配置）、告警通知（generic/feishu/wecom/telegram，覆盖后端熔断/恢复、全池不可用与订阅到期、流量告警；可在后台系统页直接配置 Webhook、冷却时间并即时生效持久化，环境变量仅作初始默认值）和站内原生转换测试页
  - 订阅管理：可按订阅 ID 单独限制请求频率（后台「设置」页）

- **内置转换器托管与 subconverter 接口适配**
  - 后台「转换器」页提供转换器目录：目前自部署后端仅支持 `subconverter` 引擎，仅支持 Docker 托管安装 subconverter 官方镜像仓库（`tindy2013/subconverter`，容器端口 25500）。安装弹窗按「转换器 → 镜像」顺序选择，内置官方 latest / 0.9.0 / 0.8.1 镜像预设并支持自定义标签或官方镜像地址（其他镜像仓库会被拒绝）；不再提供单独的快速安装卡片，也不再提供本地受管进程 / 二进制安装方式。安装表单不预填网络、容器 IP、重启策略、挂载目录与端口映射等默认值：留空项在界面中明确声明 Docker 默认行为（网络沿用全局默认、容器 IP 自动分配、重启策略不自动重启），挂载目录与端口映射需手动添加；未配置端口映射时不发布宿主机端口。旧版本遗留的进程模式实例升级后会标记为不可用，仅支持卸载后改用 Docker 重新安装。
  - Docker 托管实例支持实例级自定义配置：选择挂载网络（从 Docker 网络列表选择，留空沿用全局默认）、bind/命名卷挂载（只读/读写）、端口声明与映射（宿主机 IP 支持 IPv4 与 IPv6）、DNS、额外 Hosts、环境变量与重启策略；端口默认只声明并暴露容器端口，只有用户明确填写宿主机 IP 与端口时才创建宿主机映射，不会自动分配随机端口；挂载也仅在用户明确填写宿主机路径与容器内路径后才生效，不会自动创建匿名卷或随机宿主机路径；挂载目录、端口、DNS、Hosts、环境变量等输入项不预填示例值或默认值，未指定时由界面声明 Docker 默认行为（容器 IP 留空由 Docker 自动分配、协议留空按 tcp、重启策略留空不自动重启），可在安装时填写或安装后在「容器配置」中修改并自动重建容器；配置会随更新与回滚保留。
  - 后端页「添加节点」支持直接「关联已部署转换器」：自动带出实例的运行地址与 Token，已自动登记的转换器无需重复填写（可直接编辑该托管后端的权重/启停/超时/标签）；仅保留手动添加外部 subconverter 后端作为备用入口。
  - 托管实例自动登记为受保护的「托管后端」（`source=managed`），启停、更新、回滚、卸载都会同步后端池；Docker 更新采用蓝绿流程（新容器健康检查通过后再切换后端，失败保留旧版本并清理新容器），支持手动检查更新/更新/回滚/查看日志（弹窗支持刷新与一键复制），以及按实例开启自动更新与检查间隔（后台任务按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 定期扫描）。
  - 指标权重建议：基于各后端的请求数、成功率、EWMA 延迟与熔断状态计算建议权重，仅作为建议展示，不会自动修改后端权重。
  - **对外接口与扩展方式**：公网监听仅透出 subconverter 兼容接口（`/sub`、`/convert` 等），不暴露自定义适配器协议或内部管理接口；适配逻辑内置在本项目内，后期如需支持其他转换引擎，将在项目内部新增内置适配层扩展，不再通过外部 Adapter 容器协议接入。
  - Docker 驱动默认挂载并自动检测本机 Docker socket（`unix:///var/run/docker.sock`），无需配置即可托管转换器；也支持 `DOCKER_API_URL` / `DOCKER_HOST` 或后台「转换器 → Docker 设置」指定 `unix://`、`tcp://`、受限 `docker-socket-proxy` 的 HTTP(S) 地址（`docker-compose.managed.yml` 为可选加固层）。**Docker 连接具备宿主机容器管理权限（挂载本机 socket 等同宿主机 root 权限），请仅在可信环境使用，切勿暴露公网。**
  - 连接门禁：尚未配置 Docker 或检测连接失败时，「转换器」页仅显示连接引导与 Docker 设置区域，不显示托管实例、实例操作与权重建议；连接成功后才展示完整页面。安装弹窗按编号分区展示（转换器与镜像、实例与端口、网络与容器、挂载目录、DNS 与 Hosts、环境变量与自动更新），各区块使用不同色调的标题与描述层级。

## 文档

- 完整使用与配置指南（环境变量、双端口行为、分配与缓存设置、后台页面、管理 API、指标与告警内容、兼容迁移与注意事项）：[`docs/GUIDE.md`](docs/GUIDE.md)
- 开发、运维与仓库工作流：[`docs/development.md`](docs/development.md)、[`docs/operations.md`](docs/operations.md)、[`AGENTS.md`](AGENTS.md)、[`CONTRIBUTING.md`](CONTRIBUTING.md)、[`SECURITY.md`](SECURITY.md)

## Docker 部署（推荐）

普通用户只需要使用 Docker 镜像（**仅构建 `linux/arm64`**，适用于 ARM64 服务器 / ARM NAS / 树莓派等），镜像由 GitHub Actions 自动构建并发布到 GitHub Container Registry：

```bash
docker pull ghcr.io/geekmus/subgate:latest
```

### Docker Compose（一条命令开箱即用）

仓库内的 `docker-compose.yml` 默认直接拉取该镜像并完成以下配置，无需额外叠加文件或环境变量（首次启动后端列表为空，不会自动创建默认后端；可登录后台在「转换器」页安装托管转换器，或到「后端」页添加外部节点）：

- 发布转换入口 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}:${PORT:-27100}` 与仅宿主机回环可访问的管理后台 `127.0.0.1:${ADMIN_PORT:-27101}:${ADMIN_PORT:-27101}`；
- 使用 `./data:/data` 宿主机路径挂载（bind mount，不使用命名卷）持久化数据库与配置；
- 挂载本机 Docker socket（`${DOCKER_SOCKET_PATH:-/var/run/docker.sock}:/var/run/docker.sock`），subgate 启动后会自动识别为 `unix:///var/run/docker.sock`，后台「转换器」开箱即可安装、更新与回滚 subconverter 容器。

```bash
# 可选：cp .env.example .env 后按需修改端口、时区等；ADMIN_PASSWORD 留空会自动生成随机密码并输出到日志
docker compose up -d

# 未设置 ADMIN_PASSWORD 时，从容器日志查看随机初始密码
docker compose logs subgate 2>&1 | grep "generated random admin password"
```

启动后：

- 订阅转换入口：`http://<host>:27100/sub?target=clash&url=...`（管理路径在此端口不可达）
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅宿主机本机可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server` 后打开 `http://127.0.0.1:27101/admin/`）
- Docker 连接：自动检测容器内挂载的 `/var/run/docker.sock`；也可在 `.env` 中设置 `DOCKER_API_URL`（支持 `unix://`、`tcp://`、`http(s)://`，留空恢复自动检测）或 `DOCKER_SOCKET_PATH` 覆盖宿主机 socket 路径。后台「转换器 → Docker 设置」保存后的配置优先于环境变量。

> **安全提示**：默认挂载 `/var/run/docker.sock` 后，subgate 容器拥有与宿主机 root 等价的 Docker 控制权限，仅应在可信环境使用；如不需要后台托管转换器，可删除 `docker-compose.yml` 中挂载 `docker.sock` 的那一行。如需保留托管功能但降低权限，可改用受限 `docker-socket-proxy` 加固层（需要 Docker Compose v2.24+ 以支持 `!override` 移除默认 socket 挂载）：
>
> ```bash
> docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
> ```
>
> 加固层会启动仅内网暴露 2375 的 `docker-socket-proxy` 并注入 `DOCKER_API_URL=http://docker-socket-proxy:2375`；不要将 Docker API 或代理端口发布到宿主机/公网。后台「转换器 → Docker 设置」另有安全提示与连接测试。

如仅通过反向代理或 Docker 内网访问、不希望发布宿主机端口，可删除 `docker-compose.yml` 的 `ports` 段；端口可通过 `.env` 的 `PUBLIC_BIND` / `PORT` / `ADMIN_PORT` 调整。如管理后台必须由内网其他机器直接访问，请将管理端口绑定限制到具体内网网卡地址（如 `192.168.1.10:${ADMIN_PORT:-27101}:${ADMIN_PORT:-27101}`）并配置防火墙来源白名单，切勿发布为 `0.0.0.0:27101`。
- 如果已在后台修改过密码，后续启动不会再生成随机密码；密码以 Argon2id 加盐哈希保存在数据库，重启后保持不变

### 镜像环境变量默认值与 DPanel 等面板部署

镜像仅内置以下环境变量默认值，可直接使用或按需覆盖：

| 项目 | 镜像默认值 | 说明 |
|---|---|---|
| 环境变量 | `HOST=0.0.0.0`、`PORT=27100`、`ADMIN_HOST=0.0.0.0`、`ADMIN_PORT=27101`、`DATA_DIR=/data`、`TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock` | 可直接使用或按需覆盖 |

镜像不声明 `EXPOSE` / `VOLUME` 元数据：DPanel、Portainer 等面板检测到这些元数据时，会在只填写容器名称创建容器的情况下自动生成随机宿主机端口映射与默认挂载目录。端口与挂载路径只在这里声明，请创建容器时按需自行添加映射，不需要时保持不映射即可：

| 项目 | 容器内路径 / 端口 | 宿主机映射建议 |
|---|---|---|
| 公网转换入口 | `27100/tcp` | 按需映射，例如 `0.0.0.0:27100 -> 27100` |
| 管理后台 | `27101/tcp` | 建议仅回环映射，例如 `127.0.0.1:27101 -> 27101` |
| 数据目录 | `/data` | 推荐 bind mount，例如 `/opt/subgate/data -> /data`；未映射时数据写入容器可写层，重建容器会丢失 |
| Docker socket | `/var/run/docker.sock` | 转换器托管必需，例如 `/var/run/docker.sock -> /var/run/docker.sock`（读写；DPanel 自身容器安装时也显式挂载该路径） |

> 若未填写 `/var/run/docker.sock` 的宿主机映射，容器仍可启动，但访问「转换器」页会提示 Docker socket 未挂载。单容器创建时 DPanel/Portainer 无法从镜像元数据读取固定宿主机端口建议，请在面板中手动填写固定映射（如 `27100 -> 27100`、`127.0.0.1:27101 -> 27101`）；如需自动预设固定端口与挂载，可使用 DPanel 的 Compose 功能部署仓库 `docker-compose.yml`（已显式配置端口、`docker.sock` 与 `./data` 映射，可在其中自行调整或删除）。

### 直接使用 docker run（推荐路径挂载）

不使用 Compose 时（假设已有可访问的 subconverter 后端服务）。镜像已内置默认环境变量（含 `TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock`），不声明 `EXPOSE` / `VOLUME`；**端口需要显式传入 `-p` 才会映射到宿主机**；**请务必使用宿主机路径挂载（bind mount）持久化数据到 `/data`**。挂载 Docker socket 后即可在后台托管转换器，无需配置 `DOCKER_API_URL`：

```bash
# 准备宿主机数据目录（使用绝对路径或 $PWD/data 这类明确路径）
mkdir -p /opt/subgate/data

docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock \
  ghcr.io/geekmus/subgate:latest

# 首次启动未设置 ADMIN_PASSWORD 时，从日志查看随机初始密码
docker logs subgate 2>&1 | grep "generated random admin password"
```

- **Docker 自动连接**：挂载 `/var/run/docker.sock` 后会自动识别为 `unix:///var/run/docker.sock`；也可显式传入 `-e DOCKER_API_URL=...`（支持 `unix://`、`npipe:////./pipe/docker_engine`（Windows Docker Desktop）、`tcp://`、`http(s)://`）或 `-e DOCKER_HOST=...`。如不需要托管转换器或不希望授予 Docker 控制权限，删除 `-v /var/run/docker.sock:/var/run/docker.sock` 一行即可。
- `ADMIN_PASSWORD` 完全可选：不设置时自动生成随机初始密码并打印到容器日志；也可在后台「系统」页修改管理密码，修改后持久化到数据库。
- 如确实需要固定初始密码，可额外传入 `-e ADMIN_PASSWORD='<强密码>'`；后台修改密码后以数据库中的密码为准。
- 数据持久化建议映射宿主机路径到 `/data`（例如 `-v /opt/subgate/data:/data` 或 `-v "$PWD/data:/data"`）；镜像未声明 `/data` 卷，未传 `-v` 时数据保存在容器可写层，重建容器会丢失且不便于迁移备份。删除或更换宿主机目录会丢失数据库、配置和已修改的密码。
- 安全提示：挂载 Docker socket 等同于授予容器宿主机 root 级 Docker 控制权限，请仅在可信环境使用；如需最小权限，改用 `docker run` 时不要挂载 socket，或使用 `docker-compose.managed.yml` 的受限 socket 代理方案。

### 镜像标签与版本发布

- 镜像发布到 `ghcr.io/geekmus/subgate`，仅构建 `linux/arm64`。
- 发布版本由发布工作流按 `Asia/Shanghai` 当天日期自动生成（`YYYY.MM.DD`；同一天再次发布自动递增为 `YYYY.MM.DD.1`、`.2`…），无需手动维护版本号（`package.json` 不再声明 `version`）。
- 仅在 `main` 分支发布：只有改动涉及会进入镜像的代码或构建输入（`server/**`、`src/**`、`Dockerfile`、`package.json`、`Cargo.toml`、`Cargo.lock`、`build.rs` 等）时才会自动触发；文档、规则、Compose 配置与工作流本身变更不会触发镜像构建。也可在 Actions 页面选择 `main` 手动运行 `.github/workflows/publish-image.yml`。
- 发布前会读取 GHCR 版本标签（`tags/list`）中的最新日期版本：同一天已有发布时自动递增修订号，拒绝回退；仅存在旧格式标签（如 `main`、`latest`）时会自动迁移到当天版本。检查与测试全部通过后才发布版本标签与 `latest`，并通过构建参数 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 注入镜像内的 `/version`、提交号、分支与后台版本信息。
- 首次发布后，如 GHCR 包默认是私有的，请在 GitHub 仓库的 Packages 设置中将 `subgate` 可见性改为 Public；私有镜像需先 `docker login ghcr.io` 再拉取。
- 发布流程与发布前检查详见 [`docs/operations.md`](docs/operations.md)。

## 开发与本地构建

> 仅用于开发与贡献者从源码构建，普通部署请使用上方 Docker 镜像。

确保已安装 **Bun**（构建前端）与 **Rust / Cargo**（构建并内嵌后端）：

```bash
# 1. 安装前端依赖并构建 dist/web
bun install
bun run build:web

# 2. 编译 Rust 后端（会自动将 dist/web 内嵌进单个二进制）
cargo build --release

# 3. 启动服务
cp .env.example .env
# 按需编辑环境变量（如端口、时区）；首次启动后登录管理后台添加后端
./target/release/subgate
```

开发调试（热更新）：
- 推荐：`bun run dev` 同时启动 Vite（`http://127.0.0.1:27102/admin/`）和 Rust 后端，并自动设置 `DEV_FRONTEND_URL=http://127.0.0.1:27102`。访问 `http://127.0.0.1:27101/admin/` 会跳转到 Vite，修改 `src/web` 下文件会即时热更新。
- 或使用两个终端：`bun run dev:web` 启动 Vite（固定监听 `127.0.0.1:27102`，自动代理 `/api` 与 `/metrics` 到管理端口 `127.0.0.1:27101`，`/sub` 等转换路径到公网端口 `127.0.0.1:27100`）；`bun run dev:server` 启动 Rust 后端（未设置 `DEV_FRONTEND_URL` 时默认使用 `http://127.0.0.1:27102`，显式设为空则使用内嵌的 `dist/web`）。
- 注意：直接运行 release 二进制且未设置 `DEV_FRONTEND_URL` 时，后台页面来自编译时内嵌的 `dist/web`，修改前端后必须重新执行 `bun run build:web` 并重新构建二进制，不会热更新。
- `bun run check` 校验工作流规则、执行 Vue 类型检查并构建前端（需先 `bun install`）
- `bun run test` 运行 Rust 单元测试（需先 `bun run build:web`，保证 `dist/web` 可供内嵌）
- 开发模式（debug 构建，如 `cargo run`）未设置 `ADMIN_PASSWORD` 时，管理后台登录密码默认为 `pw`；release/Docker 未设置时会生成随机初始密码并输出到日志，可在后台「系统」页修改管理密码
- 开发分支与提交流程：日常改动在 `dev` 分支进行，通过 Pull Request 合入 `main`；详见 [`AGENTS.md`](AGENTS.md)、[`CONTRIBUTING.md`](CONTRIBUTING.md) 与 [`docs/development.md`](docs/development.md)

## 多后端配置与运维

- **后端节点管理**：打开后台「后端」页添加节点（名称、地址、Token、权重、单独超时、标签、启用、暂停接新请求），可对单个节点测试连接、编辑、删除或重新加载配置；顶部可展开分配与缓存设置。节点 Token 对应上游 `api_access_token`，转发转换请求与管理操作时由服务端自动附加 `token` 参数。
- **默认设置**：按权重轮流分配；最多尝试 2 次、总等待上限 25 秒（沿用 `UPSTREAM_TIMEOUT_MS`）、每 15 秒自动检测一次、连续失败 3 次后自动暂停 30 秒。
- **初始状态**：首次启动后端列表为空，不会自动创建「默认后端」；请登录后台在「后端」页添加节点，或在「转换器」页通过 Docker 安装托管转换器。
- **缓存**：默认关闭，可在「后端 → 分配与缓存设置」中开启（只保存在内存中，可设置有效期、最多条数、单条最大体积以及“全部后端出错时返回旧缓存”）；执行 `flushcache`、修改节点或设置会清空缓存。
- **告警**：设置 `ALERT_WEBHOOK_URL` 与 `ALERT_WEBHOOK_TYPE`（`generic` / `feishu` / `wecom` / `telegram`），Telegram 另设 `ALERT_TELEGRAM_CHAT_ID`；后台「系统」页可发送测试告警。
- **监控**：`GET http://127.0.0.1:27101/metrics` 输出 Prometheus 指标（请求数、拦截数、切换次数、缓存复用、各后端的在线 / 自动暂停 / 请求 / 失败 / 延迟状态），仅管理端口提供且需要登录（会话 Cookie 或请求头 `Authorization: Bearer <当前管理员密码>`）。
- **管理 API**：全部 `/api/admin/*` 仅在管理端口提供；除 `/api/admin/me`、`/api/admin/login`、`/api/admin/logout` 外均需登录（会话 Cookie 或 Bearer 当前管理员密码）；「系统」页可修改管理密码并持久化。
- **修改/重置管理密码**：已登录时可进入后台「系统 → 管理密码」修改（需校验当前密码，保存后其他会话失效）；忘记密码时可在服务端或容器内执行 `subgate set-admin-password '新密码'`（或省略参数从标准输入读取），命令会更新数据库中的 Argon2id 密码哈希、撤销持久登录令牌并关闭两步验证（TOTP），执行后重启服务或容器生效。
- **数据安全与配置迁移**：`SUBGATE_SECRET_KEY` 用于加密后端 Token 与订阅快照原文；后台「系统」页支持导出或导入包含后端节点、分配与缓存设置、防护设置和黑名单规则的配置（不包含请求日志与订阅快照）；数据库文件位于挂载的 `data/` 目录，包含日志、订阅快照与节点凭据，可直接按需复制备份并注意访问权限；可在「系统 → 存储与数据」查看数据库/缓存占用并按类别清理日志、快照等运行数据。
- **转换测试**：后台「转换测试」页为站内原生表单（不再嵌入外部页面、拉取远程清单或使用 localStorage 缓存），直接调用服务端 `POST /api/admin/convert-test` API：填写订阅地址、转换格式、可选指定节点与远程配置后立即显示状态码、耗时、返回大小、命中节点、尝试过程与返回内容预览；尚未配置后端时显示引导，可直接跳转到「后端」页。
- **版本号规则**：采用纯日期版本：发布为 `YYYY.MM.DD`（同一天再次发布自动递增 `.1`、`.2`…），开发构建为 `YYYY.MM.DD+dev`。镜像发布工作流按 `Asia/Shanghai` 当天日期自动计算版本，并通过构建参数 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 注入镜像；本地构建按 `APP_VERSION` 环境变量 → 仓库根目录 `VERSION` 文件 → 与当前提交精确匹配的日期 git tag（如 `v2026.12.19`）→ 当前日期 `+dev` 解析，提交号与分支优先取 `APP_COMMIT` / `APP_BRANCH`，其次取 git，缺失时显示 `unknown`。界面侧栏、`/api/admin/me` 与公网 `/version` 使用同一版本号。
- **对外版本标识**：公网 `/version` 由本服务直接生成，默认返回 `subgate v<版本号>`；在后台「设置 → 公开 /version 标识」填写提供者名称（如 `mus`）后返回 `subgate v<版本号> provided by mus`，保存后立即生效。环境变量 `VERSION_PROVIDER` 仅作为初始默认值，后台设置保存后优先使用数据库中的值。
- **精简展示与信息边界**：公网 `27100` 的 `/` 保留 header（图标、项目名、主题切换）、转换入口与内置使用说明（拼 URL 步骤、常用参数、动态示例与复制按钮），不展示仓库地址、底部链接、构建号、控制台归属信息或管理入口；公网错误页只显示状态码、简短标题与返回首页按钮。管理登录页只保留品牌、主题切换图标（跟随系统 / 浅色 / 深色循环）与密码登录表单，不展示底部链接、版本或版权信息；登录后左侧边栏仅显示品牌、日期版本号与分组导航（监控 / 节点 / 系统），顶栏显示当前页面标题、后端状态胶囊、主题切换图标与退出登录入口，`/api/admin/me` 不返回提交号、分支或构建时间。

## 安全建议

- **管理后台登录与端口隔离**：管理后台、管理 API 与 `/metrics` 需要管理员密码登录（登录页仅需密码，账号固定为管理员；可选择“保持登录（30 天免登录）”，服务端仅保存随机令牌哈希并支持每次访问滑动续期 30 天；会话使用 HttpOnly Cookie，登录失败按 5 次/分钟限速，触发后最多等待约 60 秒）。未配置 `ADMIN_PASSWORD` 时 Docker/release 启动会生成随机初始密码并输出到日志，首次登录后请在「系统」页修改管理密码；修改后的密码以 Argon2id 加盐哈希保存在数据库。`ADMIN_HOST:ADMIN_PORT` 默认只监听 `127.0.0.1:27101`；不要将管理端口暴露到公网，也不要让公网反向代理转发到 27101。Docker 中容器内需设置 `ADMIN_HOST=0.0.0.0` 才能映射端口（镜像已内置该默认值），由宿主机映射（默认仅回环）控制暴露范围。
- **仅暴露转换入口**：公网只需发布 `HOST:PORT`；该端口不提供 `/admin`、`/api/admin/*`、`/metrics`，并对 `/readconf` 等管理路径返回 403。建议在公网入口前再套一层 HTTPS 反向代理。
- 前面有 Nginx / Cloudflare / Caddy 时，在后台「设置 → 访问防护 → 反向代理 IP 透传」开启“信任反向代理请求头”，并只填写实际代理的精确 IP（默认仅 `127.0.0.1,::1`，避免整段私网导致其他容器伪造客户端 IP）；仅直连来源命中列表时才采用 `X-Forwarded-For` / `X-Real-IP` / `CF-Connecting-IP`，避免伪造请求头。
- 确保 `subconverter` 的 `25500` 端口仅监听内网/本机，防止绕过网关。
- 日志会记录明文订阅地址，订阅快照包含节点服务器、UUID/密码等敏感配置；请根据需要合理设置 `LOG_RETENTION_DAYS` 与 `SNAPSHOT_RETENTION_DAYS`，并建议配置 `SUBGATE_SECRET_KEY` 以加密落库；管理端口与数据库文件请仅在受信范围访问和备份。
