# Subgate 使用与配置指南

本文档说明功能、环境变量、后台页面、管理 API 与行为语义。初次使用先读 [README](../README.md)；部署见 [DEPLOY.md](DEPLOY.md)；开发与发版见 [development.md](development.md)、[operations.md](operations.md)。

---

## 1. 项目定位

**Subgate** 是独立设计并实现的订阅转换防护网关与运维控制台（文中 subconverter 仅指兼容协议与引擎镜像）。同一进程提供两个独立监听面：

- **公网转换入口（`HOST:PORT`，默认 `0.0.0.0:27100`）**：提供公开订阅转换页（`/`，独立轻量 Vue 3 页面，固定使用本站 `/sub`、不切换后端）、本站短链（`/d/<code>`）、subconverter 兼容公开只读接口、本地 `/version` 与 `/healthz`；负责客户端识别、黑名单、限流与请求日志。公开页和错误页的可见界面不包含仓库地址、外部底部链接或管理入口；两者均在页面 DOM 中注入与后台一致的只读隐藏版权归属声明（`meta`、JSON-LD、`body[data-*]` 等，不影响可见布局），公开页页脚仍展示 `/version` 返回的当前服务版本，并在配置提供者时展示版权信息。公开入口可在后台「公开服务配置 → 更多设置 → 公开服务」中按转换页、订阅转换接口、短链服务、聚合订阅与规则发布分别启停；关闭任一服务后其全部入口统一返回 404 页面（包括已生成的短链、聚合订阅链接与已发布规则链接，数据与配置保留；`/healthz`、`/version` 与节点脱敏回调保持可用）。依赖关系：短链服务需要订阅转换接口可用，公开短链创建接口还同时依赖公开转换页；已生成短链的 `/d/<code>` 访问不依赖公开转换页。订阅转换接口、聚合订阅与规则发布相互独立；关闭规则发布后公开页也不再返回「本站规则」远程配置分组。
- **内部管理后台（`ADMIN_HOST:ADMIN_PORT`，默认 `127.0.0.1:27101`）**：提供内嵌 Vue 3 控制台（`/admin/`）、`/api/admin/*`、`/metrics` 与 `/healthz`，通过管理员密码登录保护；未设置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，首次登录后请立即在「安全与维护 → 管理密码」修改（启动日志与后台会持续提醒），修改后的密码以加盐哈希保存到数据库。

两个监听共享 SQLite 数据库、后端池、缓存、限流状态与告警配置。每个请求只交给一个健康后端，不合并多个后端结果；同池 subconverter 应保持配置与规则集一致。

---

## 2. 核心功能与公开接口

- **请求审计与订阅识别**：记录客户端 IP 与归属地、User-Agent、目标格式、远程配置、完整请求地址、状态码、耗时、响应大小、实际后端、每次尝试、自动切换与缓存状态，并实时推送。仅当后端响应可确认为订阅配置时，提取订阅地址、域名与订阅 ID，并解析记录节点数量与流量 / 到期信息（不保存节点内容或完整响应原文）；被拦截、失败或非订阅响应不写入订阅字段。IP 归属地支持 IPv4/IPv6，内网与回环地址本地标注；在线模式并发查询多来源并加权合并，结果缓存 30 天。
- **公开订阅转换页与本站短链**：公开页 `/` 采用 Subgate 自有简洁卡片视觉（亮/暗主题、顶部工具栏）：页面采用居中单列布局，上下依次为「订阅转换工具」与「转换结果」两张等宽卡片，文案精简且各区块对齐一致，「重置」按钮位于「订阅转换工具」卡片标题右侧；所有文本输入框（含高级设置）支持纵向拖拽调整高度，结果区按「订阅短链（推荐，隐藏原始订阅地址）」在前、「订阅链接」在后展示，均为只读文本块，长链接自动换行且不可拖拽调整大小；点击「生成短链接」时仅生成并展示短链，不展开完整订阅链接（订阅链接处提示仅生成短链时隐藏），点击「生成订阅链接」时才展示完整订阅链接；高级设置默认折叠，展开后按「节点与命名」「连接与订阅」「客户端兼容」三组分区，输入项逐行排布，每个字段与开关旁提供「?」帮助按钮（桌面悬停、移动端点击查看具体说明与示例），折叠时仅在存在改动时显示已调整项数量，高级设置默认仅开启「Clash 新字段名」，其余兼容与连接开关默认关闭；默认生成类型为自动判断客户端（`target=auto`）；生成类型按「主流客户端 / 其他客户端 / 节点链接格式」分组展示，自动判断客户端位于主流客户端分组首位并带有「推荐」标签，主流客户端覆盖 Clash 兼容（Mihomo / Clash Verge / Stash）、Sing-Box（Hiddify / Karing）、Shadowrocket（小火箭，使用 `target=mixed` 通用订阅）、V2Ray（v2rayN / v2rayNG）、Surge 5/6、Loon、Quantumult X 与 Surfboard，同时保留 Surge 2/3/4、Quantumult、ClashR、Mellow、Shadowsocks SIP002/SIP008、ShadowsocksD、SSR、Trojan 等兼容格式；同一 target/ver 的客户端合并为一项，不重复列出。远程配置分组预设（默认内置 sub-web-modify 常用配置，管理员可在后台「公开服务配置 → 远程配置」按分组增删改查、排序、设置默认项、为子项设置最多 4 个自定义标签（文字 + 颜色，如「推荐」，同步显示在公开页选中项与下拉选项）并在标签颜色弹层中选用预设色或自定义颜色（可进入「编辑预设色板」维护 1–12 个快捷颜色），保存后实时下发，也可输入自定义 URL）、节点包含 / 排除、命名、更新间隔、插入默认节点与客户端专项选项；页脚贴底居中集中展示 `/version` 返回的当前服务版本，配置版本提供者时以「`© <年份> <提供者> · 版本`」形式一并展示，不使用顶部分隔线；主操作按钮首位为「生成短链接」（主色强调，短链脱敏隐藏原始订阅地址），也支持生成长链接，并可从 `/sub?...` 请求解析回填；公开页会按服务状态禁用按钮并在按钮下方显示原因：订阅转换接口关闭时「生成订阅链接」与「生成短链接」均禁用并提示接口已关闭，仅短链服务关闭时禁用「生成短链接」并提示短链服务已关闭（仍可生成订阅链接），仅公开转换页关闭时页面本身 404 且已有短链仍可访问；短链生成对同一规范化转换组合复用已有且启用、未过期的短链，不存在 / 过期 / 禁用时才生成全新短码；固定使用当前站点 `/sub`，不支持切换后端、外部短链或配置 / JS 上传。公开创建短链 `POST /api/public/short-links` 仅接受本站 `/sub?...` 目标（参数白名单、要求 `target` 与 `url`、拒绝绝对 URL / 后台路径 / 片段），按每 IP 限制创建频率（复用请求同样计入）；`/d/<code>` 直接进入同一转换与防护管线而不做 302，有效访问累计次数、更新最近访问并按设置把到期时间顺延为当前时间 + 短链有效期（60 秒内合并写库）；禁用、过期、不存在或全局关闭均返回 404。后台支持搜索筛选、新建、查看、编辑、启停、续期、删除、复制与审计。支持将 Subgate 作为其他 Subgate 的转换后端级联（实现 subconverter 兼容的 `/sub`、`/convert` 等公开接口与 `/version` 探测）；`url` / `config` 允许指向本站或其他 Subgate 的短链与转换入口进行有限层级套娃，仅当解析后形成循环引用（如同一条短链或转换入口最终指回自身）时返回 400，避免无限递归；网关转发到后端及脱敏代拉订阅时附带内部嵌套深度标记 `x-subgate-depth`，超过 16 层时拒绝以防止后端互指循环。旧版 `x-subgate-hop` 标记不再发送也不再拒绝，客户端携带的旧标记在转发前剥离。
- **节点脱敏模式（后端隔离转换）**：在后台「节点脱敏」页开启并填写后端可访问的公开基础地址后，`/sub` 与 `/d/<code>` 的缓存未命中请求由网关代拉真实订阅、解析节点并生成形态合法的假值（服务器、端口、凭据、SNI/Host、WS path、gRPC serviceName、REALITY 参数及 SS 插件选项等），所有来源统一输出仅含 `proxies:` 的 Clash YAML（链接输入先映射为 Clash 节点，VMess 链接的查询/片段后缀不透传敏感值），转发后端前剥离 `Referer` 请求头；节点名保留但会清洗其中出现的真实敏感子串（含主机、路径、端口与凭据）；假订阅仅暂存在内存 `MaskStore`（随机 128 位回调凭证、120 秒 TTL、默认同时最多 256 条 / 32 MiB），重写 `url` 为 `/__sg/f/<token>` 后交给后端；后端只看到假节点与假回调地址，返回后按 Clash YAML / JSON / Surge·QuanX INI / Base64 链接等格式还原真实值并修复模板与 `MANAGED-CONFIG` 中回显的假 URL，残留假值则 502 失败关闭。所有文本型假值统一以 `sgmask-<随机前缀>-` 开头（假 UUID 使用其十六进制前缀 `73676d61-736b` 保持合法格式），残留错误会附带标记与行列位置便于快速定位；请求结束后立即销毁假订阅、回调凭证与映射，不落库；不支持的来源格式、协议、`upload`、`filter_script`、`sort_script` 以及 `/sub2clashr`、`/surge2clash`、`/convert` 在脱敏模式下直接拒绝。该模式不隐藏节点数量、协议分布、节点名（除敏感子串外）、客户端 IP/UA；请求日志保存订阅地址、域名、订阅 ID，以及解析后的节点数量与流量 / 到期信息（`Subscription-UserInfo`），不保存节点内容、完整响应原文或订阅快照；后端自身日志 / 缓存 / 反向代理日志只能留下失效的假数据。后台「节点脱敏」页保留顶部简洁配置（仅模式开关与后端访问地址），运行概览展示活跃任务、累计成功、累计失败、暂存假订阅与后端回调次数，正在处理与处理记录任务卡展示原始处理阶段、进度、来源数、脱敏值数、后端名、最近事件与耗时；点击任务在详情弹窗中展示 Git 风格脱敏对比（红色 `-` 转换后端看到的假值 / 绿色 `+` 网关本地还原的脱敏预览，完整值不展示）与还原校验，记录假占位符的类别（主机 / 端口 / 路径 / UUID / 凭据）、首字符提示、长度、出现次数与还原次数，并汇总脱敏值数、替换次数、已还原值数与回调地址还原次数及校验状态（还原后不残留假标记 / 假 UUID / 假回调凭证）；明细不包含任何真实值，最多保留 120 条并标记截断。原订阅来源抓取受安全出站策略约束：默认禁止回环 / 内网 / 链路本地 / 云元数据地址，DNS 解析与重定向逐跳校验，确需内网订阅源时通过 `SSRF_ALLOW_PRIVATE_NETWORKS=true` 显式放开私有网段（元数据与链路本地始终阻止）。
- **黑名单与限流**：支持 IP、CIDR、域名（含子域）、订阅地址、订阅 ID、User-Agent 六类规则（永久 / 临时 / 自动封禁），以及按 IP 与订阅 ID 限流。
- **多后端与自动切换**：支持权重轮询、优先最快、固定后端（按订阅 ID / 订阅地址 / 客户端 IP）、灰度试用、按错误类型重试、总等待上限、健康探测、连续失败暂停与试探恢复、手动暂停接新请求、逐后端运维与权重建议。
- **内存缓存**：仅在内存中缓存成功结果；相同请求并发合并；全部后端失败时可返回旧缓存。
- **运维与告警**：配置导入导出、管理员操作记录、存储占用与分类清理、Prometheus `/metrics`（仅管理端口且需登录）、Webhook 告警（通用 JSON POST）与 GHCR 版本检查。

### 转发的公开路径

`/sub`、`/sub2clashr`、`/surge2clash`、`/getprofile`、`/getruleset`、`/render`、`/convert`、`/qx-rewrite`、`/qx-script`（仅 `GET`/`HEAD`，支持 `OPTIONS` 预检）；以及本站短链 `/d/<code>`（仅 `GET`/`HEAD`，支持 `OPTIONS` 预检）；另外提供维护者自用的私有聚合订阅 `/agg/<token>`（仅 `GET`/`HEAD`，输出 Clash / Mihomo YAML，不出现在公开页与公开配置接口中）；转换规则发布地址 `/rules/<token>.ini`、`/rules/<token>.yaml`（`.yml` 等效）与 `/rules/<token>.list`（无扩展名默认 `.ini`，仅已发布、启用且公开服务开关开启时可用，仅 `GET`/`HEAD`，支持 `OPTIONS` 预检）。关闭对应公开服务开关后，相关入口及其预检在路由处理前统一返回 404 页面（HTML 请求返回带品牌的 404 页，其他请求返回 `Not Found` 纯文本），包括已生成的短链 `/d/*` 与已发布规则链接 `/rules/*`；公开短链创建接口 `POST /api/public/short-links` 需公开转换页、短链服务与订阅转换接口同时开启，任一关闭即返回 404。

- 转发时过滤 Cookie、Authorization 等请求头；请求 `target=auto` 时由网关按客户端 User-Agent 解析为具体格式（Clash 兼容 / Mihomo / FlClash / Stash 等 → `clash`，Sing-Box / Hiddify / Karing → `singbox`，Shadowrocket → `mixed`，V2Ray / v2rayN / v2rayNG → `v2ray`，Surge 5/6 → `surge&ver=5`（旧主版本保留对应 `ver`），Loon → `loon`，Quantumult X → `quanx`，旧 Quantumult → `quan`，Surfboard → `surfboard`，无法识别或浏览器 UA 默认 `clash`），避免依赖 subconverter 有限的 UA 猜测返回 `Invalid target!`；浏览器类 User-Agent（`Mozilla/...`）转发时替换为 `clash-verge/v2.6.0`，其他 UA 原样透传。
- 为修复外部远程配置模板的地区分组正则与节点命名不一致（例如模板仅匹配大写 `US` 而节点名为小写 `us`、或模板注释掉日本分组）导致客户端节点已显示国旗但具体地区分组为空或仅含 `DIRECT` 的问题：转发成功且 `target` 为 `clash` / `clashr`（含 `target=auto` 解析结果）时，网关按节点名前导国旗 emoji 与大小写不敏感的地区词（带 ASCII 词边界）识别节点地区，对已有地区分组补全缺失成员，仅有 `DIRECT` 占位时替换为匹配节点，保留其余成员、顺序与 `use` / `filter` 等动态分组；当请求使用后台当前默认远程配置且模板已包含地区分组时，还会为已识别但模板未定义的地区补建地区分组（沿用现有地区分组的类型 / 测速参数，命名如 `🇯🇵 日本节点`）并加入引用多个地区组的主选择组，不修改仅引用单个地区组的专用选择组、规则目标与自定义模板的原有分组布局。
- 上游返回 `400 No nodes were found!` 时，GET/HEAD 请求自动重试最多 3 次，不计入后端失败，并在日志中记录 `empty_nodes` 尝试。
- `/get`、`/getlocal` 不对外暴露；`/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 在公网端口一律返回 403。
- `/version` 由本服务直接生成（不访问上游，`text/plain`，`Cache-Control: no-store`）：默认 `subgate v<版本号>`；后台「公开服务配置 → 更多设置 → 页脚与版本标识」保存提供者名称后返回 `subgate v<版本号> provided by <名称>`，环境变量 `VERSION_PROVIDER` 仅作初始默认值。
- 公网响应统一带 `Access-Control-Allow-Origin: *` 与安全头（`X-Content-Type-Options: nosniff`、`X-Frame-Options: DENY`、`Referrer-Policy: no-referrer`、`Permissions-Policy`、严格 CSP），不暴露版本、提交、构建时间或源码归属响应头。公开转换页使用独立构建产物 `dist/public`（嵌入后由 `/` 与 `/ui/*` 提供），脚本 / 样式 / 字体 / 接口仅允许本站，不引用外部 CDN；公开页 CSP 允许本站资源与内联主题样式，错误页仍可使用内联样式。`OPTIONS` 预检返回允许方法与固定请求头 `Accept, Content-Type, Authorization`（`/sub`、`/d/<code>` 与 `/agg/<token>` 允许 `GET,HEAD`，其余 `GET`）；未知路径预检 404，非法方法 405。
- 公开页面辅助接口：`GET /api/public/config` 返回站点名称、图标、`convertEnabled`（订阅转换接口是否可用）、短链状态（`shortLink.enabled` 实际可用性、`shortLink.serviceEnabled` 开关状态、`shortLink.disabledReason` 为 `short_link_disabled` / `convert_disabled` / 空字符串，以及默认有效期 / 自动续期配置）、按分组归并的 `remoteConfigs`（`{label,options:[{label,value,tags:[{text,color}]}]}`）与默认远程配置地址 `defaultRemoteConfig`（优先取显式默认项，否则取首项；`Cache-Control: no-store`，不含管理信息或公开访问地址）；若存在已发布、启用、勾选公开展示且全局开启规则发布的规则方案，则在 `remoteConfigs` 最前插入「本站规则」分组（选项值为绝对地址，优先取公开访问地址设置 `shortLinkPublicBaseUrl`，留空时按当前公开请求 Host 生成 `/rules/<token>.ini`）；`POST /api/public/short-links`（JSON `{"targetPath":"/sub?..."}`）创建或复用短链并返回 `{code,path,expiresAt,ttlDays,reused}`：新建返回 201 且 `reused=false`，同一目标已有启用且未过期短链时返回 200、`reused=true` 及原短链（不延长原有效期）；不存在、过期或禁用时新建全新短码。公开转换页关闭时 `GET /api/public/config` 与 `POST /api/public/short-links` 均返回 404；短链服务或订阅转换接口关闭时 `POST /api/public/short-links` 返回 404；非法目标返回 400，超出公开创建频率返回 429；公开页面不提供短链背后原始地址的解析接口，避免泄露订阅地址。

### 两个端口的行为

| 请求路径 | 公网端口（`HOST:PORT`） | 管理端口（`ADMIN_HOST:ADMIN_PORT`） |
|---|---|---|
| 兼容公开接口与预检 | 正常守卫并转发；关闭「订阅转换接口」时统一返回 404（含 `OPTIONS` 预检） | 404 |
| `/version` | 200，本服务本地生成 | 404 |
| `/healthz` | 200，`{"ok":true}` | 200 |
| `/version.json`、`/humans.txt` | 404 | 404 |
| `/admin`、`/admin/*` | 404 | 内嵌控制台静态资源；开发模式重定向到 Vite |
| `/api/admin/*` | 404 | 管理 API（`/api/admin/login`、`/api/admin/me`、`/api/admin/logout` 公开，其余需登录） |
| `/metrics` | 404 | 登录后 Prometheus 指标 |
| `/`、`/ui/*` | 200，公开订阅转换页与内嵌静态资源（`/ui/*` 不存在的文件 404）；关闭「公开转换页」时统一返回 404 | 管理端口无 `/ui/*`；`/` 默认 307 重定向到 `/admin/`；关闭 `REDIRECT_ROOT_TO_ADMIN` 时返回纯文本提示 |
| `/d/<code>` | 有效短链复用 `/sub` 转换与防护管线返回结果；无效 / 过期 / 禁用 / 短链关闭 / 订阅转换接口关闭返回 404 | 404 |
| `/agg/<token>` | 返回对应聚合分组的 Clash / Mihomo YAML；未知、停用、非法 token 或聚合订阅关闭返回 404 | 404 |
| `/__sg/f/<token>` | 节点脱敏模式请求级假订阅回调（仅 GET/HEAD、`Cache-Control: no-store`、无需登录、不写请求日志、不进入黑名单/限流）；token 无效 / 已销毁 / 过期返回 404 | 404 |
| `/api/public/config`、`/api/public/short-links` | 公开配置读取需公开转换页开启（`/api/public/config` 返回 `convertEnabled` 与 `shortLink.enabled/serviceEnabled/disabledReason`）；创建短链需公开转换页、短链服务与订阅转换接口均开启，任一关闭返回 404 | 404 |
| `/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` | 403（HTML 请求返回说明页，否则纯文本 `Forbidden`） | 404 |
| 其他未知路径 | 404（HTML 请求返回说明页，否则纯文本 `Not Found`） | 404 |

---

## 3. 部署与运行概览

生产部署推荐使用 GHCR 的 `linux/arm64` 镜像 `ghcr.io/geekmus/subgate`；`docker-compose.yml` 默认发布公网转换入口并把管理后台映射到宿主机回环，同时以读写（rw）权限挂载 Docker socket 使转换器托管开箱即用：

```bash
docker compose up -d
```

启动后订阅入口为 `http://<host>:27100/sub?target=clash&url=...`，管理后台为 `http://127.0.0.1:27101/admin/`（远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server`）。首次启动后端列表为空，请在「后端」页添加外部 subconverter 或另一台 Subgate（Subgate 可直接作为兼容转换后端级联），或在「转换器」页安装托管转换器。完整部署、镜像默认值与安全边界见 [DEPLOY.md](DEPLOY.md)。

---

## 4. 环境变量

### 基础与后端地址

| 变量 | 默认值 | 说明 |
|---|---|---|
| `TZ` | `Asia/Shanghai`（镜像默认） | 容器时区；Compose 通过 `.env` 透传 |
| `HOST` / `PORT` | `0.0.0.0` / `27100` | 对外转换入口监听地址与端口 |
| `ADMIN_HOST` / `ADMIN_PORT` | `127.0.0.1` / `27101` | 内部管理监听地址与端口；建议仅限可信网络可达。本地开发脚本 `bun run dev` 未显式设置时默认 `ADMIN_HOST=0.0.0.0`（开发默认密码 `pw`，共享局域网请设强密码或改回 `127.0.0.1`） |
| `ADMIN_PASSWORD` | 空（debug 默认 `pw`；release/Docker 默认 `password`） | 可选管理员初始密码；后台修改后的密码以加盐哈希保存在数据库并优先于环境变量与默认值 |
| `SESSION_TTL_HOURS` | `168` | 未勾选“保持登录”时的管理会话有效期（1–2160 小时）；勾选后固定 30 天并滑动续期 |
| `VERSION_PROVIDER` | 空 | `/version` 提供者名称初始默认值；后台保存后以数据库为准 |
| `UPSTREAM_TIMEOUT_MS` | `25000` | 分配与缓存设置中总等待上限（`totalTimeoutMs`）的初始默认值（1000–120000，同时派生初始单次超时）；保存过分配与缓存设置后以数据库 `routing` 为准 |
| `DATA_DIR` | `data` | 数据目录，默认数据库位于 `data/subgate.db` |
| `DB_PATH` | 自动 | 显式指定 SQLite 路径；支持 `:memory:` |
| `CLEANUP_INTERVAL_SEC` | `3600` | 后台清理任务间隔（10–86400 秒）；空闲页超过 8 MiB 时自动 VACUUM |
| `REDIRECT_ROOT_TO_ADMIN` | `true` | 管理端口访问 `/` 是否重定向到 `/admin/` |
| `DEV_FRONTEND_URL` | 空 | 开发模式管理端口 `/admin` 302 跳转地址；生产留空 |
| `SUBGATE_SECRET_KEY` | 空 | 加密主密钥：设置后后端 Token 与 TOTP 密钥使用 AES-256-GCM 加密落库；丢失或更换后旧数据无法解密 |
| `DOCKER_API_URL` | 空（自动检测本机 socket） | Docker 连接回退地址（远程 Docker 或 `docker-socket-proxy`），支持 `unix://`、`npipe:////./pipe/docker_engine`、`tcp://`、`http(s)://`；已挂载本机 socket 时优先自动检测 |
| `DOCKER_HOST` | 镜像为 `unix:///var/run/docker.sock`；直接运行二进制时自动检测 | `DOCKER_API_URL` 未设置时的标准 Docker 回退变量 |
| `DOCKER_SOCKET_PATH` | `/var/run/docker.sock` | 仅 `docker-compose.yml` 使用：宿主机 socket 路径（rw 挂载到容器内同路径） |
| `DOCKER_NETWORK` | 空 | 托管转换器默认网络（高级回退）；留空自动识别 subgate 所在网络，失败时回退 `bridge` |
| `CONVERTER_AUTO_UPDATE_CHECK_SEC` | `60` | 自动更新后台扫描间隔（10–3600 秒） |

### 防护与归属地

| 变量 | 默认值 | 说明 |
|---|---|---|
| `RATE_LIMIT_ENABLED` | `true` | 是否启用按 IP 限流 |
| `RATE_LIMIT_MAX` / `RATE_LIMIT_WINDOW_SEC` | `60` / `60` | 单个 IP 在统计窗口内的最大请求数与窗口秒数 |
| `AUTO_BAN_ENABLED` | `false` | 是否在连续触发达到阈值后自动临时封禁 IP |
| `AUTO_BAN_THRESHOLD` / `AUTO_BAN_DURATION_MIN` | `120` / `60` | 自动封禁触发次数与封禁分钟数 |
| `LOG_RETENTION_DAYS` / `LOG_MAX_ROWS` | `30` / `200000` | 日志最长保留天数（1–3650）与最大条数（1000–10000000） |
| `SUB_ID_RATE_LIMIT_ENABLED` | `false` | 是否按订阅 ID 单独限流 |
| `SUB_ID_RATE_LIMIT_MAX` / `SUB_ID_RATE_LIMIT_WINDOW_SEC` | `120` / `60` | 单个订阅 ID 的请求上限与窗口秒数 |
| `GEO_MODE` | `online` | IP 归属地初始模式：`online` / `auto` / `local` / `off` |
| `GEO_LOCAL_DB_PATH` | 空 | 本地 MaxMind GeoIP2/GeoLite2 City `.mmdb` 路径初始值（如 `/data/GeoLite2-City.mmdb`） |
| `NODE_MASK_ENABLED` | `false` | 节点脱敏模式初始开关；后台「节点脱敏」页保存后以数据库为准 |
| `NODE_MASK_PUBLIC_BASE_URL` | 空 | 节点脱敏回调基础地址初始值（必须是后端可访问的 `http(s)://域名[:端口]`，不能带路径 / 参数）；开启脱敏时必填 |
| `SSRF_ALLOW_PRIVATE_NETWORKS` | `false` | 仅控制节点脱敏抓取、聚合订阅源抓取与告警 Webhook 是否允许访问回环 / 私有网段；云元数据与链路本地地址始终阻止，DNS 解析与重定向逐跳校验；后端地址与 Docker 端点属于受信任管理配置，不受此开关限制 |

以上防护与归属地设置均可在后台「设置」页动态修改并立即生效，数据库值优先于环境变量。反向代理 IP 透传（是否信任请求头及可信代理 IP/CIDR）仅在后台「设置 → 访问防护」配置；默认可信代理仅为 `127.0.0.1,::1`，建议只填写实际反向代理地址。IP 归属地支持 `online` / `auto` / `local` / `off`：在线模式并发查询多个公共来源并加权投票（缓存 30 天），`local` 不发起外部请求，`off` 仅展示缓存与本地特殊地址；旧版单来源缓存首次查询时自动刷新，全部来源失败时沿用旧缓存。

订阅识别完全自动：网关根据响应头（`Subscription-UserInfo`、`Profile-Update-Interval`）与内容特征（Clash YAML、Surge / Quantumult X 配置段、sing-box / V2Ray JSON、SSD、节点链接或 Base64 节点链接）确认订阅，并从请求来源提取订阅地址、域名与订阅 ID（常见参数名、`/s/`、`/sub/`、`/subscribe/`、`/link/`、`/profile/` 短链、UUID、长十六进制或长随机混合串及 `/getprofile?name=`），用于区分不同订阅与日志 / 订阅统计。网关不保存订阅中的真实节点内容或响应原文，只在确认订阅响应时解析并记录节点数量与 `Subscription-UserInfo` 流量 / 到期信息（不再保存响应原文快照）；被拦截、失败或非订阅响应不写入订阅字段。

### 告警

| 变量 | 默认值 | 说明 |
|---|---|---|
| `ALERT_WEBHOOK_URL` | 空 | 告警 Webhook 初始默认值；后台保存后以数据库为准（留空即关闭） |
| `ALERT_COOLDOWN_SEC` | `300` | 同一事件冷却时间（秒） |

当前仅支持通用 Webhook（向上述地址发送 HTTP/HTTPS POST JSON）。Webhook 发送同样受安全出站策略约束（默认禁止回环 / 内网 / 元数据地址并在保存时校验，内网 Webhook 需设置 `SSRF_ALLOW_PRIVATE_NETWORKS=true`）。旧版 `ALERT_WEBHOOK_TYPE`、`ALERT_TELEGRAM_CHAT_ID` 环境变量与保存配置里的 `webhookType`、`telegramChatId` 字段已移除并忽略；如旧配置不是通用 Webhook，请在后台「通知」页重新填写。

触发事件：后端自动暂停、连接检测失败 / 恢复、后端恢复接收请求、全部后端不可用。后台「通知」页可配置并发送测试告警，同类事件按冷却时间去重。

---

## 5. 分配与缓存设置

可在后台「后端 → 分配与缓存设置」修改，保存在 SQLite 的 `routing` 配置中。

| 字段 | 默认值 | 范围 / 说明 |
|---|---|---|
| `strategy` | `weighted_rr` | `weighted_rr` 权重轮询；`least_latency` 优先最快；`sticky` 固定后端 |
| `maxAttempts` | `2` | 1–5，含首次请求；非 GET/HEAD 请求始终只尝试一次 |
| `attemptTimeoutMs` | `10000` | 500–120000；单次请求超时（可被后端单独超时覆盖） |
| `totalTimeoutMs` | `25000` | 500–600000；全部尝试共用总等待上限，且不能小于 `attemptTimeoutMs` |
| `probeIntervalSec` | `15` | 5–3600；健康探测间隔 |
| `failureThreshold` | `3` | 1–100；连续失败多少次后自动暂停 |
| `cooldownSec` | `30` | 1–3600；暂停后等待恢复时间，结束后放行一次试探请求 |
| `stickyKey` | `sub_id` | `sub_id` / `url` / `ip`，仅固定后端时使用 |
| `canaryBackendId` / `canaryPercent` | 空 / `0` | 灰度试用后端与 0–100 比例，按订阅 ID 分配 |
| `cacheEnabled` | `false` | 是否开启内存结果缓存 |
| `cacheTtlSec` | `60` | 1–86400；缓存有效期 |
| `cacheMaxEntries` | `512` | 1–10000；最大条数（超出后清理最旧） |
| `cacheMaxBodyBytes` | `2097152` | 1024–67108864；超过此大小的响应不缓存 |
| `cacheStaleIfError` | `true` | 后端出错或全部失败时返回旧缓存 |

### 错误分类与自动切换

| 后端返回 | 处理 |
|---|---|
| 连接失败 / 超时 / 读取响应失败 | 视为失败并切换下一后端 |
| `429` / `5xx` | 视为失败并切换；全部尝试失败时返回最后一个后端响应 |
| `4xx`（除 429） | 不重试、不计入自动暂停，原样返回 |
| `2xx` / `3xx` | 成功（3xx 不跟随跳转，直接透传） |
| 全部后端已暂停 | 放行一次试探请求；仍失败返回 502 |

### 缓存行为

- 仅缓存 `GET`、无请求体、后端返回 2xx、大小不超限且无 `Set-Cookie` 的结果；缓存键为 `path + "?" + query_raw`（参数顺序不同视为不同键）。
- 相同请求并发到达时只由第一个请求访问后端，其余等待并复用结果；第一个请求取消时由等待者接手。
- 后端出错时旧缓存保留上限为 `max(有效期 × 10, 3600 秒)`；`x-subgate-cache` 取值 `hit` / `miss` / `coalesced` / `stale`，`x-subgate-attempts` 为实际尝试次数。
- 响应缓存另有 128 MB 总内存上限，超过时按创建时间淘汰最旧条目；单条超过 128 MB 的响应不会缓存。
- 新增 / 编辑 / 删除后端、修改分配与缓存设置、导入配置或点击「清空结果缓存」会清空结果缓存。

---

## 6. 管理后台

导航按「监控 / 订阅 / 转换 / 系统」分组：监控包含运行概览、请求日志、短链管理、节点脱敏、黑名单；订阅包含订阅统计、订阅源、聚合分组；转换包含后端、转换器、转换规则；系统包含设置、公开服务配置、通知、安全与维护。侧边栏菜单名称与进入页面后内容区顶部标题保持一致，对应当前分组不在顶栏重复展示。

管理后台与公开转换页均支持中文 / 英文界面，默认中文；可在顶栏（登录页在右上角）切换语言并持久化到 `localStorage` 的 `sg_locale`，`html lang`、浏览器标题与 Element Plus 组件语言同步更新。后端管理 API 与公开 API 按请求头 `Accept-Language` 返回对应语言的错误与提示字段（`en` 返回英文，缺省或 `zh` 返回中文）。

管理后台仅在管理监听端口提供：`http://<admin-host>:<ADMIN_PORT>/admin/`（默认 `http://127.0.0.1:27101/admin/`）。首次打开只需输入管理员密码（管理员账号固定）：未设置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，首次登录后请在「安全与维护 → 管理密码」修改。登录成功后通过 HttpOnly、`SameSite=Strict` 的 `sg_session` Cookie 保持会话；登录页“保持登录（30 天免登录）”默认勾选，勾选后服务端仅保存随机登录凭证的 SHA-256 哈希，Cookie 有效期 30 天，每次 `GET /api/admin/me` 校验时滑动续期；未勾选时使用 `SESSION_TTL_HOURS` 内存会话。退出登录或修改密码会撤销相应会话（修改密码撤销全部会话）。管理员密码使用 Argon2id 哈希存储（旧 SHA-256 哈希登录成功后自动升级）；可在「安全与维护」页启用 TOTP 两步验证。Bearer 与登录失败共用每 IP 5 次/分钟限速（含 `GET /api/admin/me` 的 Bearer 校验）。

- **运行概览**：关键指标、每小时趋势图（近 24 小时 / 近 7 天）、后端状态、高频客户端 IP / 订阅 ID / 订阅域名排行；无请求时显示快速开始引导，页面可见时每 15 秒静默刷新概览与后端状态。
- **请求日志**：按客户端 IP、订阅 ID、域名、目标格式、后端、处理结果与时间范围筛选，关键词匹配请求地址、路径、查询参数、后端名称、错误信息、短码与对应完整链接；实时更新、按当前筛选条件流式导出 CSV / JSON（CSV 含 `request_url`、`short_code`、`resolved_url` 与 `node_count` 列，CSV 防公式注入）。列表可查看“切换×N”、缓存状态与短链标记，操作列提供详情与加入黑名单；详情弹窗展示请求信息、完整地址与复制、短码与对应转换链接、匹配规则、后端尝试记录、订阅 ID / 上游地址 / 域名、远程配置、响应类型、订阅节点数与订阅流量（上传 / 下载 / 总量 / 到期）与错误信息（不展示节点内容或完整响应原文）。
- **短链管理**：工具栏提供关键词（短码 / 备注 / 目标链接）、状态筛选（全部 / 有效 / 已过期 / 已禁用）、刷新与新建；标题下方展示全局短链开关、默认有效期、访问续期、公开访问地址与创建频率。桌面端为表格，手机端（≤639px）为语义化列表并整行点击打开详情。列表展示短码、备注、目标链接、状态（启停开关）、到期时间与剩余时间、访问次数、最近访问；操作支持复制短链 / 目标链接、查看详情与删除确认。新建弹窗填写 `/sub?...` 目标、可选自定义短码（3–32 位小写字母 / 数字 / 短横线，留空生成 8 位随机短码）、备注与有效期；目标链接创建后不可修改。详情弹窗展示短链地址、对应完整转换链接、创建 / 到期 / 最近访问 / 更新时间和访问次数，可编辑备注、启用状态与单条有效期（修改有效期按新天数从当前时间重算），支持按当前有效期续期与删除。短链变更均写入管理员操作记录。
- **节点脱敏**：独立菜单页；顶部配置卡仅保留节点脱敏模式开关与后端访问地址（保存时校验启用必填、仅 http/https、无路径 / 参数 / 账号密码），不在界面展示回调路径、回调地址预览或原理性说明，脱敏流程与限制说明见 [development.md](development.md)；「运行概览」统计条展示活跃任务、累计成功、累计失败、暂存假订阅与后端回调次数；「正在处理」仅在存在活跃任务时显示，展示每个任务的阶段（拉取 → 脱敏 → 假订阅 → 后端转换 → 还原 → 完成 / 失败）、进度条、目标、来源数、脱敏值数、后端名、最近事件与耗时；「处理记录」保留内存中最近 200 条任务（按 1.5 秒轮询刷新，关闭页面停止），不写数据库、不包含真实订阅地址或节点信息，不再在原位撑开列表。点击处理中任务或历史记录会在弹窗中查看详情：顶部展示状态与任务信息，主体为 Git 风格脱敏对比（`@@` 分组 + 红色 `-` 转换后端看到的假值 / 绿色 `+` 网关本地还原的脱敏预览，完整值不展示），展示还原校验状态（通过 / 等待处理 / 未校验）、脱敏值数、替换次数、已还原值与回调地址还原次数，支持可分类筛选、仅看未还原、加载失败重试与截断提示（超过 120 条），下方按需展示处理阶段时间线；每条记录行同时显示还原校验徽标。
- **黑名单**：按类型筛选并显示数量、启停开关、删除确认与临时有效期。
- **订阅统计**：按订阅 ID（无 ID 时按订阅地址 / 域名）汇总请求次数、关联域名、订阅地址、节点数、流量使用与到期时间；支持搜索（订阅 ID / 地址 / 域名）、状态筛选（全部 / 7 天内到期 / 已过期 / 流量紧张）、排序（最近出现 / 到期由近到远 / 流量使用最高 / 请求次数最多）、时间范围、加入黑名单与 CSV / JSON 导出（列表最多展示最近 500 条并标注范围，CSV 含 `key`、节点数、upload/download/total/expire 列）。概览展示订阅总数、到期提醒（7 天内到期 / 已过期）、累计请求与有流量数据；表格展示订阅、地址、请求、节点、流量使用、到期时间与最近出现；详情弹窗展示订阅响应标签、请求次数、节点数、流量、到期、首次 / 最近出现时间、节点数趋势、流量使用趋势、订阅地址列表（复制 / 加入黑名单）与最近 50 条请求（含节点与流量列，可切换查看请求详情）；不再保存或展示订阅快照与节点原文；平板与桌面端使用表格，手机端（≤639px）改为可点击的卡片式列表，点击条目打开详情弹窗。
- **订阅源**：面向单人部署维护机场订阅：添加 / 编辑 / 启停 / 删除订阅源，可设置名称、订阅地址（仅 http/https）、User-Agent（留空使用 `clash-verge/v2.6.0`）、备注与刷新间隔（分钟，留空跟随默认，最小 1 分钟）；新增或修改地址 / UA 后自动抓取一次，卡片展示解析格式、节点数、流量进度与到期时间、最近刷新时间、刷新间隔与失败原因；支持单个刷新、刷新全部，右上角「默认刷新间隔」可设置全局默认间隔（默认 360 分钟 / 6 小时，最小 1 分钟，修改后即时生效），后台按各启用订阅源的有效间隔（自定义优先，否则使用默认）自动刷新并在失败后按间隔重试。订阅源抓取统一使用安全出站客户端，默认拦截回环 / 内网 / 元数据目标并校验 DNS 与重定向（内网自建源需显式设置 `SSRF_ALLOW_PRIVATE_NETWORKS=true`）。
- **聚合分组**：把多个订阅源组合成私有转发分组（MiSub 风格）：填写分组名称与说明，勾选订阅源（支持全选 / 清空），设置包含 / 排除节点名称关键词（不区分大小写，`|` 或换行分隔）、是否自动生成地区策略组与启用开关；卡片展示当前输出节点数、地区分组计数、订阅路径 `/agg/<token>`、累计 / 最近拉取时间，支持复制路径、编辑、重置 token 与删除。生成结果固定为 Clash / Mihomo YAML：自动跳过剩余流量 / 到期提示等说明节点，重名节点自动追加序号，地区分组覆盖香港 / 台湾 / 日本 / 新加坡 / 美国 / 韩国 / 英国 / 德国及其他，并生成「🚀 节点选择」「⚡ 自动选择」策略组与 `GEOIP,CN,DIRECT` / `MATCH` 基础规则。
- **后端**：显示汇总指标、分配与缓存设置、顶部工具（刷新、全部检测）及后端卡片（状态、指标、12 小时柱状图、权重、超时、版本、检测连接；版本与后端地址完整换行不截断，编辑 / 删除图标位于标签行右侧）；支持添加 / 编辑后端与暂停接新请求。上游 subconverter 的 `/readconf`、`/refreshrules`、`/flushcache` 仅作用于其自身配置 / 缓存（且 `/flushcache` 要求请求 Token 与后端 `API_TOKEN` 一致，托管转换器无法满足），后台不再提供对应维护动作，网关结果缓存统一通过「清空结果缓存」清理。
- **转换规则**：独立菜单页「转换 → 转换规则」用于编写、校验、发布和导出订阅转换规则。每个规则方案由名称 / 说明、启停与公开展示开关、策略组（`select` / `url-test` / `fallback` / `load-balance`，支持成员 / 正则、测速地址、间隔、超时与容差）、规则集引用（`classical` / `domain` / `ipcidr`，`text` / `yaml`，URL 与更新间隔）和分流规则列表组成；规则编辑采用无限画布工作台：画布按从上到下的顺序连接「流量进入」、规则卡片与兜底规则，缺失 `MATCH` / `FINAL` 时显示可点击补齐的虚线兜底节点；桌面端画布自动填满主内容区剩余高度，工具栏提供全屏 / 退出全屏按钮（全屏时覆盖整个视口，Esc 退出；若快捷菜单或语法速查打开则先关闭浮层）。支持拖动画布平移、滚轮平移、Ctrl / ⌘ + 滚轮缩放、拖动规则卡片调整画布位置、适应画布与自动整理；规则匹配顺序仍以列表顺序为准，可通过节点或属性面板的上移 / 下移调整，也可以直接拖动节点之间的连线（桌面端悬停高亮并显示拖拽光标，触摸端在连线上显示圆形手柄）把下游规则拖到目标位置，拖动时显示移动卡片虚线框、蓝色插入指示线与活动连线，松手后生效并支持撤销；节点重叠时点击、右键或长按哪个卡片，该卡片即被置顶显示。画布与规则卡片支持快捷菜单：桌面端右键、触摸端长按约 0.5 秒触发（移动超过阈值自动取消长按并继续拖拽/平移，长按不会连带打开属性面板）；规则卡片菜单提供编辑规则、上移 / 下移、复制规则、复制规则文本、编辑目标策略组与删除规则，画布菜单提供添加规则、补齐兜底规则、粘贴规则（读取剪贴板中的有效规则行并跳过重复项与已存在的兜底规则）、撤销 / 重做、适应画布、自动整理与规则语法速查；菜单会自动避让视口边缘，支持方向键 / Home / End 导航、Esc、点击外部、滚轮与窗口滚动关闭，属性面板、源码编辑区与输入框内保留系统原生右键菜单；触摸设备左侧新手向导会显示长按提示。左侧栏包含「新手向导」（三步提示、局域网防泄漏 / 广告拦截 / 国内直连 / 流媒体 / AI 分流等可一键插入到兜底规则前的规则模板与规则语法速查）、「策略组」（新建、编辑、删除；改名会同步更新引用该组的规则目标与其他策略组成员）、「规则集」以及「命中测试」（按当前草稿顺序离线测试域名 / IP，命中后可自动选中并定位节点）。点击规则卡片打开右侧属性面板（手机端为固定底部抽屉），可在「常用 / 全部类型」间切换，编辑规则类型、匹配内容、目标策略（纯下拉选择 + 快捷策略标签，未在策略组中定义的策略仍会保留为选项并给出提示）、`no-resolve`，并实时查看规则文本预览与自然语言说明；策略组类型、规则集行为 / 格式与规则类型等分类设置均为下拉选择，不做可自由输入的下拉输入框；非兜底规则自动插入到最后一条兜底规则之前。工具栏提供添加规则、缩放、适应画布、自动整理、画布 / 源码模式切换（源码模式带行号，每行一条规则）、撤销 / 重做（最多 60 步）与语法速查；校验状态条与问题列表可点击定位到对应规则、策略组或规则集。方案名称、说明、启停与公开展示开关、发布状态、公开地址、预览生成结果、导出 JSON / INI / YAML / LIST、下线与重置令牌集中在「方案与发布」弹窗。支持常见 Clash 规则类型（`DOMAIN*`、`IP-CIDR` / `IP-CIDR6`、`GEOIP` / `GEOSITE`、`RULE-SET`、`MATCH` / `FINAL` 及逻辑规则等），保存草稿时规范化行格式与空行 / 注释，校验错误不会阻断保存草稿但会阻止发布；支持提交前校验（规则语法、CIDR / 端口 / ASN、策略是否已在策略组定义、规则集引用、`MATCH` 兜底与重复提示）、按当前草稿顺序的离线命中测试（域名 / IP，GEOIP / GEOSITE / RULE-SET / 逻辑规则会跳过并注明数量）以及按格式预览生成结果。草稿保存与发布分离：发布时生成不可变只读快照并递增版本号，公网地址只读取最近一次发布快照，后续修改草稿不会影响线上内容；支持下线（保留草稿与版本）、重置发布令牌（旧链接立即失效）、删除、复制 INI / YAML / LIST 地址与查看累计 / 最近拉取时间。发布地址提供 `/rules/<token>.ini`（subconverter 外部配置，包含 `[custom]`、`enable_rule_generator=false`、`overwrite_original_rules=true`、`custom_proxy_group` 与按原顺序生成的 `ruleset`，`RULE-SET` 转为 `clash-classic|domain|ipcidr:` URL）、`/rules/<token>.yaml`（Clash / Mihomo rule-provider，`payload:` 列表，省略策略字段、`MATCH`、`RULE-SET` 与逻辑规则）和 `/rules/<token>.list`（同内容的纯文本规则列表）；发布且勾选「展示在公开页」后自动进入公开页远程配置「本站规则」分组（值为绝对 INI 地址）。支持导出 JSON（含 `format/version/profile`，可再导入为未发布草稿）、INI、YAML、LIST 文件；导入支持本页导出的 JSON 备份、subconverter INI 外部配置（如 CM / ACL4SSR，兼容 `custom_proxy_group` 的 select / url-test / fallback / load-balance 与测速间隔 / 超时 / 容差、`ruleset` / `surge_ruleset`、`[]` 内联规则、相对规则集地址与 `!!import:` 片段远程展开；无 Clash `ruleset` 时回退读取 `surge_ruleset`）、Clash / Mihomo YAML 配置（`proxy-groups` / `rule-providers` / `rules`）或直接粘贴远程配置 URL（经安全出站校验抓取）；导入自动保存为未发布草稿，缺少 `MATCH` / `FINAL` 兜底规则或规则目标与策略组名仅空格 / 大小写不同时自动修复并记录提示。规则方案上限为 128 个策略组、每组 128 个成员、256 个规则集引用与 10000 条规则；同时记录操作审计与拉取次数。
- **公开服务配置**：位于「系统 → 公开服务配置」的独立菜单页管理公开转换页相关配置，页面按站点品牌、远程配置与底部默认折叠的「更多设置」组织，首屏只展示高频的站点品牌与远程配置，不直接暴露公开服务开关；「更多设置」展开后按公开服务、短链与页脚版本标识分块显示，折叠状态不残留额外间距且内部控件不可聚焦（支持键盘展开 / 收起与减少动态效果偏好），保存时若隐藏区域存在校验错误会自动展开并定位到对应字段，后台「短链管理」页的「短链设置」按钮会跳转到本页并自动展开「更多设置」定位到短链分块；仅在存在修改时显示保存栏（支持 Ctrl/⌘+S），离开未保存页面时二次确认。「公开服务」以响应式卡片网格展示五个默认开启的独立服务：公开转换页（`/`、`/ui/*`、`/api/public/config`）、订阅转换接口（`/sub`、`/convert` 等及依赖转换的短链入口）、短链服务（`/d/<code>`、`/api/public/short-links`）、聚合订阅（`/agg/*`）与规则发布（`/rules/*`），每张卡片包含服务图标、用途说明、入口路径标签与自绘状态开关（直接显示已开启 / 已关闭文字与勾选态）；「更多设置」标题始终显示「公开服务 X/5 已开启」状态标签（全部开启为绿色、部分开启为黄色、全部关闭为红色），「访问自动续期」同样使用该状态开关；服务依赖与反馈：短链服务需要订阅转换接口可用，公开短链创建接口还依赖公开转换页，已生成短链 `/d/*` 不依赖公开转换页；订阅转换接口关闭时短链服务开关保留但卡片标记暂不可用，公开转换页关闭时短链卡片提示已有短链仍可访问但公开创建接口返回 404，规则发布卡片说明关闭后公开页不再展示「本站规则」分组；`/api/public/config` 同步下发 `convertEnabled` 与 `shortLink.enabled/serviceEnabled/disabledReason`，公开页据此禁用「生成订阅链接 / 生成短链接」按钮并展示具体原因；短链管理页服务状态显示已开启 / 不可用 / 部分可用 / 已关闭并附原因说明，规则列表与规则编辑器发布弹窗显示规则发布关闭横幅，聚合分组页显示聚合订阅关闭横幅，提示均可跳转到「公开服务配置 → 公开服务」。关闭后对应公网入口（含已生成短链、聚合订阅链接与已发布规则链接）统一返回 404 页面，保存立即生效，不影响后台管理、`/healthz`、`/version` 与节点脱敏回调；开发模式下直接访问公开页 Vite（`27103`）同样校验「公开转换页」开关。站点品牌支持站点名称与图标自定义（图标支持 PNG/JPG/WebP/SVG/ICO/GIF/AVIF，位图自动压缩为 128×128），留空使用内置居中的抽象 SVG 双门标记，保存后同步侧栏、登录页、公开转换页、错误页、浏览器标题与 favicon。远程配置采用分组导航与配置列表（非表格），桌面端分组栏与配置列表按视口高度伸展并在各自区域内独立滚动（约 `clamp(480px, calc(100dvh - 280px), 720px)`）；移动端与平板改为上下单列布局，分组选择以无内部滚动条的紧凑双列网格完整展示，配置面板高度随内容自适应并保留 60/68dvh 上限（配置过多时配置列表内部滚动）；移动端与平板单列布局下分组名称、规则名称及默认选中横幅完整换行显示（不截断），标签另起一行，配置操作区保留「设为默认 / 编辑 / 删除」文字按钮与上移 / 下移图标，分组计数与默认星标右对齐，桌面端保持单行紧凑列表：左侧切换分组，右侧在组内新增 / 编辑 / 删除配置（校验分组、名称、http(s) URL、长度与必填项），支持新增分组、重命名 / 删除分组、上移 / 下移分组与组内配置、设为默认项（仅切换默认标记，不改变分组与配置的原有位置），并可按关键词搜索分组、名称、标签或地址；每个配置可添加最多 4 个自定义标签（文字最多 16 个字符 + `#RRGGBB` 颜色，默认内置首项「推荐」标签），公开页选中项与下拉选项同步展示；标签行使用紧凑色块按钮，点击后在弹层内选择预设色块、使用系统取色器或输入 `#RRGGBB` 自定义颜色，弹层底部可进入「编辑预设色板」弹窗维护 1–12 个快捷颜色（默认 8 个，支持点击色块修改、添加 / 移除与恢复默认），页面外侧不再展示独立色板卡片；默认内置 sub-web-modify 的 7 组 96 项配置；显式默认项作为公开页默认选中项（未显式指定时回退首项），列表行背景保持一致，仅通过「默认」标签与分组星标标识默认项，保存配置后即时同步公开转换页。远程配置支持批量导出与导入：导出弹窗按分组 / 条目勾选后下载 JSON（`format: "subgate.remote-configs"`、`version: 1`、`groups: [{name, items: [{label, url, tags, isDefault}]}]`，仅包含所选条目，若未显式设置默认项则导出当前生效的默认项标记）；导入支持选择 / 拖入 JSON 文件或粘贴内容，先解析预览并校验，再勾选要导入的分组与配置项，可为每个来源分组选择保留原分组、合并到已有分组或指定新分组，选择跳过 / 覆盖 / 追加同分组同地址重复项，以及是否应用导入文件中的默认配置标记；非法条目会标记原因并禁止勾选，导入后超过最多 300 项时阻止提交，导入结果写入当前草稿并在保存配置后生效（支持与既有配置一起继续编辑 / 排序 / 删除）。短链服务总开关位于「更多设置 → 公开服务」，短链分块位于「更多设置 → 短链」，可配置默认有效期（天，默认 90）、公开创建频率上限（次/分钟/IP，默认 10）、公开访问地址（可选，仅协议 / 域名 / 端口，用于后台复制完整短链与规则发布地址；留空时短链复制相对路径、规则发布配置地址按当前公开请求 Host 生成）与访问自动续期（默认开启，有效访问将到期时间顺延为当前时间 + 该短链有效期）。「更多设置 → 页脚与版本标识」可填写提供者名称，留空不显示，保存后同步公开页页脚版权信息与 `/version` 返回。
- **设置**：按访问防护、IP 归属地与日志保留分组，底部提供前往转换器的快捷入口；关闭的配置项自动折叠，仅在存在修改时显示保存栏（支持 Ctrl/⌘+S），离开未保存页面时二次确认。
- **通知**：独立菜单页，仅支持通用 Webhook；配置 Webhook 地址与同类告警冷却时间，保存立即生效并持久化，可发送测试告警。
- **安全与维护**：配置导入导出（可选包含后端 Token 与告警配置，导入前预览覆盖范围并在单事务应用）、管理密码修改、TOTP 两步验证、存储与数据占用查看 / 分类清理，以及最近 20 条操作记录（支持流式导出 CSV / JSON）。
- **界面与品牌**：登录页只保留品牌、主题切换与密码表单；后台采用扁平化控制台布局，桌面端固定左侧边栏，`<1024px` 改为顶部抽屉导航；支持亮 / 暗 / 跟随系统主题（`localStorage` 的 `sg_theme`）、移动端适配、可访问表单与字段级校验，当前页面写入 URL hash。平板与桌面端列表以表格展示（支持拖拽表头边界调整列宽，拖拽手柄常驻显示，最后一列固定不可拖拽，列宽按页面与桌面 / 平板断点保存在本地）：列表页表格卡片填充剩余视口高度，表头固定，数据超出时在表格内容区滚动，分页栏保持可见；数据较少时按实际内容展示、不再强制保留固定行数空白，短视口下由主内容区整体滚动，弹窗内表格按内容自然高度滚动。手机端（≤639px）日志、短链、订阅、黑名单、操作记录、存储明细以及弹窗内节点/最近请求表统一改为语义化卡片列表：顶层列表卡片与页面内容等宽、间距 8px、圆角 12px，卡片高度随内容自适应并采用紧凑信息行，主区域点击进入详情或展开节点详情；嵌入卡片或弹窗内的移动列表改为无边框分隔行，不再嵌套独立卡片；弹窗头部与底部固定、内容区滚动，转换器「操作记录」弹窗内容区填满可用高度、最近操作列表与实时日志区按剩余空间伸展并在内部滚动。按钮、菜单、开关、标签、分页、弹窗标题栏与表头等交互 / 装饰元素不可被选中，输入框、表格业务数据与可复制链接保持可选；单行输入框不对值使用省略号截断，失焦后横向滚动归零（占位符保留省略号）；页面级交互控件保持至少 34–36px 触控高度；内层滚动区滚到边界后继续滚轮或触摸滑动可透传带动主内容区或页面滚动。公开页高级配置、公开服务配置「更多设置」、后台「分配与缓存设置」与移动端日志「更多筛选」等折叠区域使用平滑高度 + 透明度过渡，收起后不可聚焦且不残留额外间距，并遵循减少动态效果偏好；嵌套弹窗保持底层弹窗不关闭，遮罩 / 关闭按钮 / Esc 仅关闭最上层，打开版本信息等弹窗不会关闭侧边栏或移动端导航抽屉。设置页区块间距统一为 12px（手机 10px）、区块内边距 16/14/12px；概览趋势图在平板/手机分别保持至少 280/300px 高度、后端池保持至少 220px 高度；公开页远程配置下拉高度按视口自适应（桌面最高 440px、手机最高 380px）。所有后台页面统一保留主内容区上下留白（桌面 20px、平板 16px、手机顶部 12px / 底部 20px）；概览页在高视口下填满剩余高度，内容超出时按内容撑开并由主内容区滚动，滚动到底部时与其他页面一样保留底部留白，首尾内容不得贴住视口边缘。站点名称与图标可在「公开服务配置 → 站点品牌」自定义（图标支持 PNG/JPG/WebP/SVG/ICO/GIF/AVIF，位图自动压缩为 128×128），留空使用内置居中的抽象 SVG 双门标记；保存后同步侧栏、登录页、公开转换页、错误页、浏览器标题与 favicon。
- **默认密码提醒与信息边界**：未修改默认管理密码时，顶栏下方持续显示修改提醒条，点击「去修改」定位到安全与维护页管理密码区域；`/api/admin/me` 返回版本号、站点品牌信息与 `usingDefaultPassword`（未登录时恒为 `false`，不返回提交号、分支或构建时间）。管理端 SPA、公开转换页与公开错误页均注入只读隐藏归属信息（DOM `meta`、JSON-LD `#project-jsonld`、`body[data-*]`、`#app-version-info`、`window.__SUBGATE_ATTRIBUTION__` 及控制台归属输出），不影响可见布局；公开页面仍不输出构建提交号、分支、构建时间、`humans.txt`、`version.json` 等构建元数据，且可见界面不包含仓库地址、外部底部链接或管理入口。

### 后端 Token 规则

- 新增后端时 Token 可留空；编辑时留空表示保持现有 Token，也可清除已保存 Token。接口不回显明文，只返回 `hasToken`。
- 转发转换请求时剔除客户端顶层 `token` 参数并附加后端 Token；上游管理路径 `/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 不在后台提供入口，并在公网端口一律返回 403。
- 配置 `SUBGATE_SECRET_KEY` 后以 AES-256-GCM 加密存储；未配置时按本地信任边界明文存入 SQLite。

---

## 7. 管理 API

管理 API 仅在管理监听端口（默认 `127.0.0.1:27101`）提供，需要登录鉴权：

- 浏览器登录后自动携带 HttpOnly `sg_session` Cookie（未勾选“保持登录”为内存会话，勾选后为 30 天滑动续期的持久化凭证）；
- 脚本 / 监控可使用 `Authorization: Bearer <当前管理员密码>`（未设置 `ADMIN_PASSWORD` 时默认密码为 `password`）；
- 未登录访问受保护接口返回 `401`；登录与 Bearer 校验失败按每 IP 5 次/分钟触发 `429` + `Retry-After`；修改密码后其他会话失效并清空当前 IP 的失败记录；
- 响应错误与提示字段支持双语：请求头 `Accept-Language` 含 `en` 时返回英文，缺省或 `zh` 返回中文（默认中文），适用于管理 API 错误、任务阶段与日志消息、聚合等提示字段；
- 公网端口对所有 `/api/admin/*` 返回 404，管理端口仍建议只从受信网络访问。

| 方法 | 路径 | 说明 |
|---|---|---|
| `GET` | `/api/admin/me` | 当前登录状态与版本号（`authenticated`、`authRequired`、`expiresAt`、`usingDefaultPassword`、`version`；未登录时 `usingDefaultPassword` 恒为 `false`） |
| `POST` | `/api/admin/login` | 密码登录（body `{"password":"...","remember":true,"totp":"123456"}`，`remember` 默认 `false`；启用 TOTP 时缺少 `totp` 返回 401 且含 `totpRequired: true`） |
| `POST` | `/api/admin/logout` | 退出登录并清除服务端会话与 Cookie |
| `PUT` | `/api/admin/password` | 修改管理员密码（需要登录，body `currentPassword` / `newPassword`；成功后其他会话失效并刷新当前 Cookie） |
| `GET` | `/api/admin/security/totp` | 查询两步验证是否启用（`{ "enabled": bool }`） |
| `POST` | `/api/admin/security/totp/setup` | 生成待验证的 TOTP 密钥（返回 base32 `secret` 与 `otpauthUri`，未启用前不生效） |
| `POST` | `/api/admin/security/totp/enable` | 提交 6 位验证码启用两步验证（body `{"code":"123456"}`） |
| `POST` | `/api/admin/security/totp/disable` | 关闭两步验证（body `currentPassword` 与 `code`） |
| `GET` | `/api/admin/stats?hours=24` | 概览统计（1–168 小时） |
| `GET` | `/api/admin/events` | SSE 实时日志事件 |
| `GET/DELETE` | `/api/admin/logs` | 日志分页查询 / 按 `olderThanDays` 清理或清空全部 |
| `GET` | `/api/admin/logs/export?format=csv\|json` | 按筛选条件流式导出全部匹配日志（CSV 含 `request_url`、`short_code`、`resolved_url` 与 `node_count` 列，不包含节点内容或完整响应原文） |
| `GET` | `/api/admin/logs/storage` | 日志存储统计 |
| `GET` | `/api/admin/storage` | 存储占用总览（主库 / WAL / SHM、表条数与页占用、保留策略、缓存条数） |
| `POST` | `/api/admin/storage/cleanup` | 分类清理（body `targets` 支持 `requestLogs` / `auditLogs` / `ipGeoCache` / `responseCache`；执行 `VACUUM` 并截断 WAL） |
| `GET` | `/api/admin/logs/{id}` | 日志详情 |
| `GET/POST` | `/api/admin/blacklist` | 列表 / 新增规则 |
| `PATCH/DELETE` | `/api/admin/blacklist/{id}` | 修改 / 删除规则 |
| `GET/PUT` | `/api/admin/settings` | 读取 / 保存全部运行时设置（防护、公开服务开关 `publicPageEnabled`/`publicConvertEnabled`/`publicAggregationEnabled`/`publicRulesEnabled`、公开页品牌、短链、节点脱敏开关与公开基础地址、页脚版本标识、远程配置及标签预设色板） |
| `GET` | `/api/admin/node-mask/status` | 节点脱敏模式实时状态：开关、公开基础地址、活跃 / 最近任务阶段时间线与统计（仅内存，不落库）；活跃任务附带 `details` 明细，最近任务仅带 `detailSummary` |
| `GET` | `/api/admin/node-mask/tasks/{id}` | 按任务 ID 读取脱敏明细与汇总（仅含假占位符、类别、首字符提示、长度、出现次数、还原次数，不包含真实值）；任务不存在返回 404 |
| `GET/POST` | `/api/admin/short-links` | 分页查询短链（`query`、`status=active\|expired\|disabled`、`page`、`pageSize`） / 新建短链（`targetPath`，可选 `code`、`note`、`ttlDays`） |
| `PATCH/DELETE` | `/api/admin/short-links/{id}` | 修改备注 / 启停 / 有效期（传入 `ttlDays` 时按新值从当前时间重算到期时间） / 删除短链 |
| `GET/POST` | `/api/admin/backends` | 后端列表 / 新增后端（可选 `adapter`，默认且当前仅支持 `subconverter`，未知值返回 400） |
| `PATCH/DELETE` | `/api/admin/backends/{id}` | 编辑 / 删除后端 |
| `POST` | `/api/admin/backends/{id}/probe` | 立即检测节点连接 |
| `GET/PUT` | `/api/admin/routing` | 读取 / 保存分配与缓存设置 |
| `GET/DELETE` | `/api/admin/cache` | 缓存统计 / 清空缓存 |
| `GET` | `/api/admin/audit?page=1&pageSize=20` | 操作记录分页 |
| `GET` | `/api/admin/audit/export?format=csv\|json` | 按时间倒序流式导出操作记录 |
| `GET` | `/api/admin/subscriptions?hours=720&limit=100` | 订阅统计汇总（含 `key`、订阅 ID、完整订阅地址、域名、请求次数、节点数 `nodeCount`、流量 `upload`/`download`/`total`、到期 `expire` 与 `latestLogId`；无订阅 ID 时按订阅地址 / 域名分组；不包含节点内容或响应原文） |
| `GET` | `/api/admin/subscriptions/export?hours=720&limit=500&format=csv\|json` | 导出时间范围内订阅汇总 |
| `GET` | `/api/admin/ip-geo?ips=1.1.1.1,2001:4860:4860::8888` | 批量查询 IP 归属地（最多 100 个） |
| `GET` | `/api/admin/config/export?includeSecrets=false` | 导出配置 JSON（`includeSecrets=true` 时包含后端 Token 与告警配置） |
| `POST` | `/api/admin/config/import` | 导入配置 JSON（先完整校验，再单事务应用） |
| `GET/POST` | `/api/admin/aggregation/sources` | 订阅源列表（含 `defaultRefreshIntervalMinutes`）/ 添加订阅源（支持 `refreshIntervalMinutes`，0 表示跟随默认；添加后自动抓取一次） |
| `POST` | `/api/admin/aggregation/sources/refresh` | 刷新全部启用订阅源 |
| `PATCH/DELETE` | `/api/admin/aggregation/sources/{id}` | 编辑（可设置 `refreshIntervalMinutes`，最小 1 分钟）/ 删除订阅源（删除同时清理聚合分组中的引用） |
| `POST` | `/api/admin/aggregation/sources/{id}/refresh` | 立即刷新单个订阅源 |
| `GET/POST` | `/api/admin/aggregation/profiles` | 聚合分组列表（含节点数 / 地区分组统计）/ 新建分组 |
| `PATCH/DELETE` | `/api/admin/aggregation/profiles/{id}` | 编辑 / 删除聚合分组 |
| `POST` | `/api/admin/aggregation/profiles/{id}/reset-token` | 重置分组订阅链接 token（旧链接立即失效） |
| `GET/POST` | `/api/admin/rules` | 规则方案列表（含 `publicBaseUrl` 与默认模板 `defaultContent`）/ 新建规则方案（名称、说明、启停、公开展示、`content`；未提供内容时使用默认模板） |
| `POST` | `/api/admin/rules/import` | 导入规则方案：兼容导出的 JSON 备份对象（`{profile:{...}}` 或直接规则方案对象）、`{content, filename?, format?, name?, description?, sourceUrl?}` 外部内容（自动识别 JSON 备份 / subconverter INI / Clash YAML，或单个 http(s) URL 经安全出站抓取）与 `{url, name?, description?, format?}`；保存为未发布草稿并生成新令牌，响应附带 `importSummary`（格式、来源与提示） |
| `POST` | `/api/admin/rules/validate` | 校验规则内容（返回 `validation.valid`、`errors`、`warnings`、计数与兜底策略） |
| `POST` | `/api/admin/rules/preview` | 按 `format=ini\|yaml\|list` 预览草稿生成结果（校验不通过时返回空内容与校验明细） |
| `POST` | `/api/admin/rules/test` | 按当前草稿顺序离线测试域名或 IP 的命中规则（返回命中行 / 策略 / 检查与跳过数量） |
| `GET/PUT/DELETE` | `/api/admin/rules/{id}` | 读取（含内容、校验结果与发布链接）/ 保存草稿（支持部分字段更新）/ 删除规则方案 |
| `POST` | `/api/admin/rules/{id}/publish` | 校验并发布不可变快照（递增 `revision`；校验失败返回 422 与 `validation`） |
| `POST` | `/api/admin/rules/{id}/unpublish` | 下线规则方案（保留草稿与版本，公网地址立即返回 404） |
| `POST` | `/api/admin/rules/{id}/reset-token` | 重置发布令牌（所有公网规则地址立即轮换） |
| `GET` | `/api/admin/rules/{id}/export?format=json\|ini\|yaml\|list&source=draft\|published` | 导出当前草稿或最近发布快照（JSON 可重新导入；INI / YAML / LIST 导出要求内容通过校验） |
| `GET/PUT` | `/api/admin/alerts/settings` | 读取 / 保存告警配置（保存立即生效并持久化） |
| `POST` | `/api/admin/alerts/test` | 使用当前已保存配置发送测试告警 |
| `GET` | `/healthz` | 存活检查（公网与管理端口均提供） |
| `GET` | `/metrics` | Prometheus 指标（仅管理端口，需登录） |
| 兼容保留 | `/api/admin/backend/status` | 旧版单后端状态接口，返回池聚合结果 |

转换器、版本检查、权重建议等专用接口见第 10 节。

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

# 检测单个后端连接
curl -X POST http://127.0.0.1:27101/api/admin/backends/2/probe \
  -H "Authorization: Bearer $ADMIN_PASSWORD"

# 公网转换入口示例
curl "http://127.0.0.1:27100/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc"
```

---

## 8. 指标与告警负载

### Prometheus 指标（管理端口 `/metrics`）

公网端口不提供 `/metrics`；管理端口需要登录鉴权（会话 Cookie 或 `Authorization: Bearer <ADMIN_PASSWORD>`）：

```bash
curl -H "Authorization: Bearer $ADMIN_PASSWORD" http://127.0.0.1:27101/metrics
```

- `subgate_build_info{version,commit,branch}`、`subgate_uptime_seconds`、`subgate_alert_configured`
- `subgate_requests_total`、`subgate_requests_allowed_total`、`subgate_requests_blocked_total`、`subgate_requests_ratelimited_total`、`subgate_requests_errors_total`
- `subgate_failover_requests_total`、`subgate_cache_hits_total`、`subgate_cache_misses_total`、`subgate_cache_coalesced_total`、`subgate_cache_stale_total`、`subgate_cache_enabled`、`subgate_cache_entries`
- `subgate_requests_latency_ms_bucket`、`subgate_requests_latency_ms_sum`、`subgate_requests_latency_ms_count`、`subgate_empty_nodes_retries_total`
- `subgate_database_logical_bytes`、`subgate_database_free_bytes`、`subgate_database_disk_bytes`、`subgate_database_wal_bytes`
- `subgate_logs_total`、`subgate_logs_expired_pending`、`subgate_logs_over_limit_pending`、`subgate_logs_retention_days`、`subgate_logs_max_rows`、`subgate_logs_oldest_timestamp_seconds`、`subgate_logs_database_bytes`
- `subgate_backends_total`、`subgate_backends_enabled`、`subgate_backends_healthy`、`subgate_backends_open_circuit`
- 按 `backend="<名称>",id="<id>"`：`subgate_backend_up`、`subgate_backend_circuit_open`、`subgate_backend_requests_total`、`subgate_backend_success_total`、`subgate_backend_failures_total`、`subgate_backend_failovers_in_total`、`subgate_backend_latency_ms`
- `subgate_converters_total`、`subgate_converters_running`；按 `converter="<名称>",id="<id>",engine="<引擎>",driver="<驱动>"`：`subgate_converter_up`

### Webhook 负载

POST JSON：`{"event","level","title","message","timestamp","service":"subgate"}`（当前仅支持通用 Webhook，HTTP 2xx 视为发送成功）。

---

## 9. 数据存储与兼容迁移

- **日志**：`request_logs` 同时受 `LOG_RETENTION_DAYS` 与 `LOG_MAX_ROWS` 约束；清理任务启动时执行一次，之后按 `CLEANUP_INTERVAL_SEC` 运行，先删过期日志再删超出条数的最旧日志。清空日志或清理存储后执行 `VACUUM` 并截断 WAL；清空 `auditLogs` 时本次操作仍会写入新审计记录。
- **存储占用与清理**：`GET /api/admin/storage` 与后台「安全与维护 → 存储与数据」展示主库 / WAL / SHM、逻辑大小、空闲页、各表条数（含 `short_links`、`rule_profiles`）与页占用、日志保留策略及缓存条数；`POST /api/admin/storage/cleanup` 支持 `requestLogs`、`auditLogs`、`ipGeoCache`、`responseCache`，不会删除后端、黑名单、设置或短链（过期 / 禁用短链保留供审计，由管理员在「短链管理」页手动删除）。

SQLite 表：

- `request_logs`：请求日志（含 `backend_id`、`backend_name`、`attempt_count`、`failover`、`attempts_json`、`cache_status`、`response_kind`、`node_count`、`userinfo_json`、`short_code`、`resolved_url` 等列；旧 `route_rule` / `route_reason` 忽略）。`node_count` 与 `userinfo_json` 仅保存解析后的订阅节点数量与流量 / 到期信息，不保存节点内容或响应原文。通过 `/d/<code>` 访问时 `path` 保持短链路径，转换字段由解析后的 `/sub?...` 生成，`short_code` 与 `resolved_url` 记录短码及对应的完整正常转换链接。
- `backends`：后端配置（`url` 唯一；`adapter` 默认 `subconverter`；旧 `engine` / `capabilities_json` 忽略）。
- `blacklist`：黑名单规则。
- `short_links`：本站短链（`code` 唯一、`target_path` 为规范化 `/sub?...`、`note`、`ttl_days`、`enabled`、`expires_at`、`last_accessed_at`、`access_count`、创建 / 更新时间；过期与禁用记录不会自动删除）。
- `settings`：防护设置、公开服务开关（`publicPageEnabled`、`publicConvertEnabled`、`publicAggregationEnabled`、`publicRulesEnabled`，旧库缺失时默认开启）、短链设置（`shortLinkEnabled`、`shortLinkDefaultTtlDays`、`shortLinkSlidingRenewal`、`shortLinkPublicBaseUrl`、`shortLinkCreatePerMinute`）、远程配置（`remoteConfigs`，JSON 数组 `{group,label,url,tags:[{text,color}],isDefault?:boolean}`，至多保留一项 `isDefault=true`，未标记时回退首项作为公开页默认；未保存时回退内置默认值）、标签预设色板（`remoteConfigTagPalette`，1–12 个 `#rrggbb` 颜色，空值回退默认 8 色）与 `routing` 策略 JSON（旧 `capabilityFilterEnabled` / `rules` 忽略）。
- `admin_audit`：管理员操作记录。
- `ip_geo`：IP 归属地缓存（有效期 30 天；旧单来源缓存首次查询自动刷新，清理 `ipGeoCache` 同时清空内存失败缓存）。
- `admin_remember_tokens`：记住登录令牌哈希与过期时间（不在清理范围内）。
- `agg_sources`：订阅源配置（含自定义刷新间隔 `refresh_interval_minutes`，0 表示跟随默认）、抓取状态（`last_fetch_at`、`last_status`、`last_error`、`format`、`node_count`、流量 / 到期）与已解析节点缓存 `nodes_json`。
- `agg_profiles`：聚合分组配置（`token` 唯一、`source_ids_json`、包含 / 排除关键词、`region_groups`、启停、`last_access_at` / `access_count`）。
- `rule_profiles`：转换规则方案（`name`、`description`、唯一 `token`、`enabled`、`listed_public`、`sort_order`、草稿内容 `content_json`、最近发布快照 `published_json`、`revision`、`published_at`、`last_access_at` / `access_count` 与创建 / 更新时间）；发布快照独立存储，未发布或下线状态 `published_json` 为空。

兼容性说明：

- 首次启动后端列表为空，不会从环境变量创建默认后端；请在后台添加后端或安装托管转换器。
- 旧日志字段缺失时默认 `attempt_count=1`、`failover=false`、`attempts=[]`，`short_code` 与 `resolved_url` 默认为空；旧数据库启动时自动创建 `short_links` 表并通过 `ensure_column` 补齐日志新列（含 `userinfo_json` 与 `node_count`）；旧版 `/api/admin/backend/status` 返回兼容结构。新版本不再创建或写入 `subscription_snapshots` / `subscription_nodes` 表，但会在确认订阅响应时继续写入 `request_logs` 的 `userinfo_json`（流量与到期信息）与 `node_count`（解析后的节点数量）列；旧库中已有的历史快照数据不会自动删除，如无需保留请先备份并自行清理。
- 旧 `admin_sessions` 表不再使用；管理员密码哈希为 `argon2id$<salt>$<hash>`（旧 `salt:sha256hex` 仍可验证并在登录后自动重写）；TOTP 密钥保存在 `adminTotpSecret`（配置密钥时加密），CLI 重置管理员密码会删除该设置。
- 配置导入时后端按 URL 合并（未提供 Token 保留原值，未出现在导入中的后端会被删除），策略与防护设置（含短链设置）覆盖为导入值，黑名单按 `(type, pattern)` 合并；短链记录不随配置导入导出。
- 本地 MMDB 文件不写入 SQLite，由管理员自行放置（如 `/data/GeoLite2-City.mmdb`）。

---

## 10. 转换器托管与接口适配

### 10.1 托管转换器（仅 Docker）

后台「转换器」页仅支持 `subconverter` 引擎（容器端口 25500）与 Docker 驱动；不再支持本地受管进程；后端传输契约由内置适配器实现（当前仅支持 `subconverter`）。「后端」页仍可手动添加外部 subconverter 或 Subgate 后端（`source=manual`、`adapter=subconverter`），托管实例不会替换它们。

- **转换器目录**：仅内置 `subconverter` 引擎，默认且唯一内置的镜像为社区增强版 `asdlokj1qpi23/subconverter:latest`（v0.9.9 系列，支持 Sing-box / Clash Meta 与 anytls、mieru、hysteria2、tuic 等新协议）；镜像可选「社区增强版（`latest`）」或自定义标签 / 受支持镜像地址（纯标签补全为 `asdlokj1qpi23/subconverter`，允许 `docker.1ms.run/` 等镜像前缀，如 `docker.1ms.run/asdlokj1qpi23/subconverter:latest`），其他镜像仓库（包括官方 `tindy2013/subconverter`）会被拒绝。此前已安装的官方镜像实例仍可继续启停、更新与回滚，不受新安装限制影响。安装表单不预填挂载、端口、网络、静态 IP、重启策略或环境变量等默认值；未指定项采用 Docker 默认行为（不自动映射端口、不创建匿名卷、不分配随机宿主机路径）。
- **实例命名**：实例名称由用户自定义并原样使用——例如填写 `abc`，Docker 容器名、网络别名与托管后端名均为 `abc`（不拼接前缀、ID 或后缀）。名称需以字母或数字开头，仅允许字母、数字、`-`、`_`，长度 2–40 个字符，且不能与宿主机已有容器重名。升级前的旧容器名与 `转换器:<名称>` 后端名会在启动及后续启动 / 重建时迁移；目标名称被占用时不会强行改名，并返回明确的名称冲突提示。
- **Docker 连接**：通过 Docker Engine API 管理带 `subgate.managed=true` 标签的容器；Unix 下默认自动检测本机 `/var/run/docker.sock`，Windows 需显式提供 `npipe:////./pipe/docker_engine`。连接地址优先级为已挂载本机 socket > 后台 / API 保存的手动地址 > `DOCKER_API_URL` > `DOCKER_HOST`；未挂载本机 socket 时可使用 `unix://`、`tcp://`、`http(s)://`（受限 `docker-socket-proxy`）回退。`DOCKER_NETWORK` 仅作高级回退，留空时自动识别 subgate 所在网络，无法识别回退 `bridge`；托管容器通过容器 IP 直连，健康探测绕过系统代理。
- **连接门禁**：尚未配置 Docker 或连接检测失败时，「转换器」页仅展示连接引导（状态、检测结果、错误、重新检测与挂载说明）；连接成功后展示完整实例管理与 Docker 连接信息。
- **容器配置**（保存于 `converter_instances.docker_config_json`，安装时或卡片「容器配置」中修改后自动重建）：
  - `network`：从 Docker 网络列表选择挂载网络，留空自动识别；不支持 `host` / `none`。网络接口返回 IPv4 子网、网关与已占用 IP。
  - `ipAddress`：可选容器 IPv4 静态地址（留空由 Docker 分配）；按子网、网关校验，写入 `IPAMConfig.IPv4Address`；Docker 默认 `bridge` 不支持固定 IP。
  - `mounts`：最多 16 条 bind 挂载或命名卷 `{source, target, readOnly}`；容器内路径必须以 `/` 开头且不能重复。
  - `ports`：最多 32 条 `{hostIp, hostPort, containerPort, protocol}`；始终写入 `ExposedPorts`，仅在显式填写 `hostPort` 时生成 `PortBindings`（不自动分配随机端口；填写 `hostIp` 时必须同时填写 `hostPort`）；`hostIp` 支持 IPv4/IPv6，协议支持 `tcp`/`udp`，留空按 `tcp`。主端口始终声明暴露，安装后可在此处配置映射。
  - `dns`（最多 8 个 IPv4/IPv6）、`extraHosts`（最多 16 条 `host=ip`，支持 IPv6 与 `host-gateway`）、`restartPolicy`（`no` / `on-failure` / `always` / `unless-stopped`，留空按 Docker 默认 `no`）、环境变量（每行 `KEY=VALUE`，最多 32 个）。
  - 不提供 privileged、capabilities、device/GPU、host PID、自定义 Docker socket 等特权选项；代理模式无需额外放行 `EXEC`、`VOLUMES`、`SYSTEM` 等权限。
  - 带固定宿主机端口或固定容器 IP 的实例在重建 / 更新 / 回滚时会先停旧容器以避免占用冲突，因此会短暂中断；新容器健康检查或切换失败时自动恢复旧容器。停止状态实例修改配置会移除旧容器，下次启动按新配置重建。
- **生命周期与操作任务**：安装后自动启动并探测 `GET /version`；支持启动、停止、重启、卸载（同时删除托管后端，不删除镜像）与查看容器日志（最近 300 行）。安装、卸载、启停、重启、检查更新、更新、回滚、改配置与自动更新扫描均作为后台任务执行，带 `?async=1` 时立即返回 `202 { task }`；任务记录状态、阶段、耗时与日志（内存保留最近 40 条、每条 500 行，重启清空），页面「操作记录」可查看实时日志。
- **更新与回滚**：先解析远端镜像摘要（优先 Docker Engine `/distribution/{image}/json`，失败回退镜像仓库匿名 v2 接口），按需拉取新镜像；蓝绿更新先将旧容器重命名为 `<名称>-previous-<后缀>` 释放名称，再创建启动同名新容器、健康检查、切换托管后端地址并清空缓存，最后删除旧容器。任一步失败会清理新容器、恢复旧容器原名并保留旧实例运行。成功后保留上一版本镜像 ID 可一键回滚。每个实例可开启 `autoUpdate` 与 `updateIntervalSec`（60–86400 秒），后台按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 扫描到期实例，也可手动触发扫描。
- **托管后端保护与关联**：托管后端在后端页禁止修改地址 / Token 或直接删除，需在转换器页卸载；编辑时只更新权重、启停、超时与标签（重建时保留自定义标签）。「添加后端」默认提供「关联已部署转换器」，自动复用实例运行地址与 Token，已登记实例直接进入托管后端编辑；异常未登记时可调用 `POST /api/admin/converters/{id}/bind-backend`（实例未运行返回错误）。仍可切换为手动填写外部后端。
- **升级兼容**：旧进程模式实例会在启动时标记为不可用并禁用其托管后端，仅允许卸载后改用 Docker 重新安装；`POST /api/admin/converters` 对 `driver=process` 返回 400。

安全提示：Docker 连接具备宿主机容器管理权限（挂载本机 socket 等同 root 权限），请仅在可信环境使用，切勿把 Docker API 或代理端口暴露到公网；需要降低权限时使用受限 `docker-socket-proxy`（`docker-compose.managed.yml`）。

### 10.2 对外接口与内置适配

- 对外仅透出公开订阅转换页与 `/ui/*` 静态资源、本站短链 `/d/<code>`、订阅聚合私有链接 `/agg/<token>`、转换规则发布链接 `/rules/<token>.ini|.yaml|.list`、公开辅助接口 `/api/public/config` 与 `/api/public/short-links`、subconverter 兼容接口（`/sub`、`/convert` 等，仅 `GET`/`HEAD`）、`/version` 与 `/healthz`；其中公开转换页、订阅转换接口、短链服务、聚合订阅与规则发布可在后台「公开服务配置 → 更多设置 → 公开服务」中分别关闭，关闭后对应入口统一返回 404 页面。不提供用户自定义适配器协议（后端适配器由内置代码提供）、路由规则 / 模拟或能力画像接口。公开页与 `/api/public/config` 不暴露聚合分组或订阅源信息。
- 真实客户端 IP、Token 注入、UA 处理、空节点重试、订阅识别、后端选择、失败切换与缓存均内置于本项目；旧配置或请求中的 `engine`、`capabilities`、`capabilityFilterEnabled`、`rules` 字段会被忽略，`POST /api/admin/backends/{id}/capabilities/probe` 与 `POST /api/admin/routing/simulate` 已下线（404），日志不再记录 `routeRule` / `routeReason`。
- 后端适配器：`server/backend_adapter.rs` 定义 `BackendAdapter` 契约，统一封装代理请求 URL / 查询与 Token 注入、探测请求与响应解析、空节点响应识别与重试上限；当前实现 `SubconverterAdapter`，后端记录与视图通过 `adapter` 字段标识类型（默认 `subconverter`，未知类型在创建 / 更新时返回 400），后续新增后端类型只需实现适配器并在转发 / 探测链路按类型调度。
- 服务端出站安全（SSRF 防护）：节点脱敏原订阅抓取、聚合订阅源抓取与告警 Webhook 统一通过 `server/net_guard.rs` 的安全出站客户端发出，校验协议与主机、解析并过滤 / 固定 DNS 地址、禁用环境代理绕过、重定向逐跳校验（最多 5 次）；默认拒绝回环、RFC1918 私网、CGNAT、链路本地、组播 / 保留地址、IPv6 ULA / 链路本地 / IPv4 映射与云元数据地址及 `localhost` / `.local` / `.internal` 等本地域名。公开 `/sub` 等请求转发前同样拦截 `url` / `config` 中的字面量私有地址、本地域名与元数据地址（直链节点源与 `data:` 源除外）；自建内网订阅 / 聚合源或内网 Webhook 需显式设置 `SSRF_ALLOW_PRIVATE_NETWORKS=true`，此时仍始终阻止元数据与链路本地地址；管理后台配置的后端地址与 Docker 端点属于受信任管理配置，保留对内网 / 回环服务的访问能力。

### 10.3 指标权重建议

`GET /api/admin/backends/weight-suggestions` 基于成功率与 EWMA 延迟计算建议权重：成功率越高、延迟越低得分越高；熔断或离线后端降权，请求数不足 5 的后端保持当前权重。结果包含当前 / 建议权重、请求数、成功率、延迟、理由与“不会自动修改”提示；后台「转换器 → 权重建议」可手动应用。

### 10.4 管理 API 与配置

- `GET /api/admin/version/check`：检查 GHCR 公共镜像日期版本标签，返回当前 / 最新版本、是否有更新与仓库地址。
- `GET /api/admin/converters/catalog`：转换器目录（仅 subconverter、驱动仅 docker）、默认配置与安全警告。
- `GET/POST /api/admin/converters`：实例列表 / 安装（仅支持 `engine=subconverter` 与 `driver=docker`；端口需为 1–65535，静态 IP 创建前预校验）。
- `GET/PATCH/DELETE /api/admin/converters/{id}`：详情 / 修改自动更新配置或 Docker 容器配置（运行中实例重建，遗留进程实例仅允许卸载）/ 卸载。
- `POST /api/admin/converters/{id}/start|stop|restart|check-update|update|rollback`；`GET /api/admin/converters/{id}/logs?tail=200`（容器日志）。上述操作以及创建、删除、带 `dockerConfig` 的 `PATCH`、自动更新扫描均支持 `?async=1` 返回任务，否则同步响应。
- `GET /api/admin/converters/tasks`、`GET /api/admin/converters/tasks/{task_id}`：最近操作任务列表与单个任务阶段、状态和日志。
- `POST /api/admin/converters/auto-update/run`：立即执行一次到期自动更新扫描。
- `POST /api/admin/converters/{id}/bind-backend`：将已部署转换器关联为托管后端（已关联时幂等返回，可附带 `weight` / `enabled` / `drain` / `timeoutMs` / `tags`）。
- `GET/PUT /api/admin/converters/settings`、`POST /api/admin/converters/settings/test`：Docker 连接信息（含 `dockerApiUrlSource` 来源与 `detectedDockerApiUrl` 自动检测结果）、兼容手动设置接口与连通性测试。
- `GET /api/admin/converters/docker/networks`：列出 Docker 网络（自动补查详情以兼容 Docker 29+ 列表省略容器信息的行为）。
- 环境变量：`DOCKER_API_URL`、`DOCKER_HOST`、`DOCKER_NETWORK`、`CONVERTER_AUTO_UPDATE_CHECK_SEC`；`CONVERTERS_DIR` 不再提供配置。数据库新增 `converter_instances` 表（含 `docker_config_json`），`backends` 表新增 `source` 与 `adapter`（默认 `subconverter`）。

### 10.5 订阅聚合（私有分发）

面向单人部署自用的 MiSub 风格能力：不提供多租户，公开页保持订阅转换入口不变，聚合分组与输出链接仅由维护者使用。

- **抓取与解析**：订阅源由后台按设置的 User-Agent 抓取（重定向最多 5 次，超时 20 秒，响应上限 8 MB），复用现有节点解析器识别 Clash YAML、sing-box / V2Ray JSON、Surge、Quantumult X、明文 / Base64 节点链接；同时读取 `Subscription-UserInfo` 记录上传 / 下载 / 总量 / 到期。抓取失败保留上次成功节点并记录失败原因；默认刷新间隔由运行时设置 `aggDefaultRefreshMinutes` 控制（默认 360 分钟 / 6 小时），单个订阅源可通过 `refresh_interval_minutes` 设置自定义分钟间隔（最小 1 分钟，0 表示跟随默认）；后台每 15 秒扫描一次，按有效间隔自动刷新启用的订阅源（失败后同样按间隔重试），新增 / 修改地址或 UA 后立即刷新。
- **分组输出**：按分组勾选的订阅源顺序合并节点，包含 / 排除关键词按节点名称匹配（不区分大小写）；自动过滤剩余流量 / 到期时间等说明节点；支持从 Clash YAML、VMess JSON 与常见节点 URI（SS / SSR / VMess / VLESS / Trojan / Hysteria2 / TUIC / AnyTLS / HTTP / SOCKS5）还原为 Clash 节点，重名自动追加序号。输出包含 `proxies`、`proxy-groups`（节点选择、自动选择及按需生成的地区选择组）与基础规则（`GEOIP,CN,DIRECT`、`MATCH`），固定使用 Clash / Mihomo YAML 格式。
- **私有链接**：`GET /agg/<token>` 供客户端拉取当前启用分组（`token` 为 24 位随机小写字母数字，可在后台重置；停用、未知或非法 token 返回 404），响应不包含订阅源 URL 与管理信息，节点配置按 Clash 客户端订阅需要正常包含服务器与认证字段；停用或重置 token 后旧链接立即返回 404，后台记录累计拉取次数与最近拉取时间；后台关闭「聚合订阅」公开服务开关后所有 `/agg/*` 统一返回 404，订阅源与分组配置保留。公开页与 `/api/public/config` 不展示任何聚合入口。
- **管理接口与数据**：见管理 API 表与 SQLite `agg_sources` / `agg_profiles`；相关操作写入管理员操作记录（`aggregation.source.*` / `aggregation.profile.*`）。

---

## 11. 注意事项与已知限制

1. **管理端口隔离**：管理后台、管理 API 与 `/metrics` 需要登录；默认只监听 `127.0.0.1:27101`。远程管理优先 SSH 端口转发，不要通过公网反向代理暴露管理端口；前方有反向代理时在后台开启 IP 透传并仅填写实际代理 IP/CIDR，同时确保代理层清理客户端传入的转发头。
2. **后端同构**：同池 subconverter 应保持配置、规则集与外部网络可达性一致；不同配置建议使用固定后端或独立实例。
3. **缓存与敏感信息**：结果缓存仅存在于内存、默认关闭；请求日志会记录订阅地址（以及从地址提取的域名与订阅 ID），并记录解析后的节点数量与流量 / 到期信息（不保存节点内容与响应原文），请合理设置日志保留策略并限制数据库与备份访问范围。建议配置 `SUBGATE_SECRET_KEY` 加密后端 Token 与 TOTP 密钥；密钥丢失或更换会导致旧 Token / TOTP 密钥无法解密。旧版本遗留的订阅快照表若未清理可能仍包含历史节点原文，建议先备份再评估清理。
4. **Token 与代理**：服务端会按后端注入 Token；非 GET/HEAD 请求不进行失败切换重试；网关会完整缓冲后端响应后再返回，超大响应可在后端 / 网络层限制或调整 `cacheMaxBodyBytes`。
5. **告警送达**：Webhook 依赖目标地址可达且返回 2xx，可先发送测试告警验证。
6. **多实例限制**：限流计数、自动暂停、缓存与待验证 TOTP 密钥保存在单进程内存，数据库为单机文件；多实例部署需要额外共享状态与固定入口设计。本地 MMDB 需在容器内可挂载访问，归属地结果依赖本地库或第三方接口。
7. **订阅解析**：网关仅对经过本服务且被确认为订阅配置的请求提取订阅地址、域名与订阅 ID，并解析记录节点数量与流量 / 到期信息；不保存节点内容、完整响应原文或订阅快照；少数自定义格式或 `proxy-providers` 即使无法解析节点，也不影响日志与订阅统计记录。
8. **浏览器验收**：界面迭代需在桌面、平板、手机与短视口下检查亮 / 暗主题及受影响弹窗，详见 [AGENTS.md](../AGENTS.md)。
