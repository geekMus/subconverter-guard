<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="104" height="104" alt="Subgate logo">
</p>

<h1 align="center">Subgate</h1>

<p align="center"><strong>在 subconverter 兼容协议之上独立实现的订阅转换防护网关与运维控制台。</strong></p>

<div align="center">

[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

技术栈：Rust（Axum + Tokio + rusqlite）+ Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Bun ≥1.3.14

界面与接口文案支持中文 / 英文双语，默认中文；公开页与后台顶栏可切换语言并本地持久化，服务端按 `Accept-Language` 返回对应语言的错误与提示字段。

**中文** | [English](README_EN.md)

</div>

---

## 特性

- **双端口隔离**：公网入口（`HOST:PORT`，默认 `27100`）仅提供 subconverter 兼容公开只读接口、本地 `/version`、`/healthz`、公开订阅转换页（`/`，固定使用本站 `/sub`）、本站短链（`/d/<code>`）、维护者私有聚合订阅（`/agg/<token>`，不在公开页展示）与转换规则发布链接（`/rules/<token>.ini` / `.yaml` / `.list`，仅已发布且启用的规则方案）；管理后台、`/api/admin/*` 与 `/metrics` 仅监听 `127.0.0.1:27101`（可配置），在公网端口一律 404 / 403。后台「系统 → 公开服务配置 → 更多设置 → 公开服务」以响应式卡片网格与自绘状态开关分别启停公开转换页、订阅转换接口、短链服务、聚合订阅与规则发布（五项默认全部开启，标题与每张卡片均显示当前状态；关闭任一服务后其全部入口——包括已生成短链、聚合订阅链接与已发布规则链接——统一返回 404 页面，数据与配置保留；依赖关系：短链服务需要订阅转换接口可用，公开短链创建接口还依赖公开转换页，已生成短链的 `/d/*` 访问不依赖公开转换页，订阅转换接口、聚合订阅与规则发布相互独立；订阅转换接口关闭时短链服务标记暂不可用，公开转换页关闭时公开配置与创建接口返回 404 且已有短链仍可访问）。公开服务配置页首屏优先展示站点品牌与远程配置，公开服务开关、短链与页脚版本标识默认收在页面底部「更多设置」中，展开后可继续配置；保存校验失败涉及隐藏项时会自动展开并定位。服务端对节点脱敏原订阅抓取、聚合订阅源抓取、告警 Webhook 与公开请求转发的 `url`/`config` 目标实施 SSRF 防护（默认禁止本地、内网、链路本地与云元数据地址，DNS 解析与重定向逐跳校验；确需访问自建内网订阅 / Webhook 时可设置 `SSRF_ALLOW_PRIVATE_NETWORKS=true`，元数据与链路本地始终阻止）。
- **公开转换页与本站短链**：公开首页 `/` 为独立轻量 Vue 3 订阅转换页，采用 Subgate 自有简洁卡片视觉（亮 / 暗主题、顶部工具栏）：页面采用居中单列布局，上下依次为「订阅转换工具」与「转换结果」两张等宽卡片，「重置」按钮位于「订阅转换工具」卡片标题右侧；所有文本输入框（含高级设置）支持纵向拖拽调整高度，结果区按「订阅短链（推荐，隐藏原始订阅地址）」在前、「订阅链接」在后展示，均为只读文本块，长链接自动换行且不可拖拽调整大小，点击「生成短链接」时只展示短链而不展开完整订阅链接，点击「生成订阅链接」时才展示完整订阅链接；高级设置默认折叠，展开后按「节点与命名」「连接与订阅」「客户端兼容」三组分区，输入项逐行排布，每个字段与开关旁提供「?」帮助按钮（桌面悬停、移动端点击查看具体说明与示例），折叠时仅在存在改动时显示已调整项数，默认生成类型为自动判断客户端，高级设置中仅默认开启「Clash 新字段名」，其余兼容与连接开关默认关闭；生成类型按「主流客户端 / 其他客户端 / 节点链接格式」分组展示，自动判断客户端位于主流客户端分组首位并带有「推荐」标签，主流客户端覆盖 Clash 兼容（Mihomo / Clash Verge / Stash）、Sing-Box（Hiddify / Karing）、Shadowrocket（小火箭，使用 `target=mixed` 通用订阅）、V2Ray（v2rayN / v2rayNG）、Surge 5/6、Loon、Quantumult X 与 Surfboard，同时保留 Surge 2/3/4、Quantumult、ClashR、Mellow、Shadowsocks SIP002/SIP008、ShadowsocksD、SSR、Trojan 等兼容格式；同一 target/ver 的客户端合并为一项，不重复列出。远程配置分组预设（默认内置 sub-web-modify 常用配置，管理员可在后台「公开服务配置 → 远程配置」按分组增删改查、排序、设置默认项、为子项设置最多 4 个自定义标签（文字 + 颜色，如「推荐」，显示在公开页下拉选项与选中项）并在标签颜色弹层中选用预设色或自定义颜色、进入「编辑预设色板」维护 1–12 个快捷颜色，也可输入自定义地址）、节点筛选 / 重命名 / 更新间隔、插入默认节点与客户端专项选项，固定使用本站 `/sub` 且不提供后端切换；页脚贴底居中集中展示当前服务版本（`/version`），配置提供者时一并展示版权信息；主操作按钮首位为「生成短链接」（`/d/<code>`，以主色强调），也支持生成长链接（相同转换参数复用已有有效短链，仅在不存在、过期或禁用时新建）以及从 `/sub?...` 链接回填表单。「公开服务配置 → 远程配置」还支持批量导出与导入：导出时可勾选分组 / 条目下载 JSON 备份；导入时支持选择 JSON 文件或粘贴内容，解析预览后按分组与条目勾选、映射目标分组、选择跳过 / 覆盖 / 追加重复项及是否应用默认标记，写入当前草稿并在保存配置后生效。后台「短链管理」页支持搜索筛选、新建、启停、续期、编辑备注 / 有效期、删除和复制；「公开服务配置 → 更多设置 → 公开服务」可分别启停公开转换页、订阅转换接口、短链服务、聚合订阅与规则发布（关闭后对应入口统一返回 404 页面，`/healthz`、`/version` 与脱敏回调保持可用）；「公开服务配置 → 更多设置 → 短链」可配置默认有效期（默认 90 天）、访问自动顺延、公开访问地址（同时用于拼接规则发布完整地址）与创建频率上限。短链访问直接复用现有防护、缓存与日志流程，日志及 CSV / JSON 导出同时记录短码与对应完整转换链接。公开页按服务状态禁用生成按钮并展示原因：订阅转换接口关闭时禁用「生成订阅链接」与「生成短链接」并提示接口已关闭；仅短链服务关闭时禁用「生成短链接」并提示短链服务已关闭，仍可生成订阅链接；仅公开转换页关闭时页面本身返回 404，已有短链仍可访问。公开页同时注入不影响可见布局的只读隐藏版权归属信息（`meta`、JSON-LD、`body[data-*]`、`#app-version-info`、`window.__SUBGATE_ATTRIBUTION__` 与控制台声明）。
- **兼容公开接口与上游适配**：转发 `/sub`、`/convert`、`/getprofile`、`/getruleset`、`/render` 等公开路径并支持 CORS 预检；浏览器 UA 自动替换为 Clash Verge Rev UA，上游返回 `400 No nodes were found!` 时自动重试最多 3 次；上游 Token 由服务端注入；Clash 系输出（含 `target=auto` 按 UA 解析为 Clash 的客户端）会按节点国旗与大小写不敏感的地区词校正地区分组，补全被模板正则漏掉的节点，并在使用默认远程配置时为模板省略的已识别地区补建分组（其余模板分组顺序、规则与选择器引用保持不变）；后端池支持直接添加另一台 Subgate（`/version` 与 `/sub` 等公开接口兼容 subconverter）进行有限层级级联，已移除旧版 `x-subgate-hop` 防套娃拦截，仅保留循环引用解析与内部转发深度上限（`x-subgate-depth`，最多 16 层）以避免无限递归；上游管理路径（`/readconf`、`/updateconf`、`/refreshrules`、`/flushcache`）不在后台提供入口，并在公网端口一律返回 403。
- **请求审计与订阅识别**：记录真实客户端 IP 与归属地、User-Agent、`target`、完整请求地址、实际后端、每次尝试、自动切换与缓存状态并实时推送；后台「订阅统计」汇总每个订阅的请求次数、节点数、流量使用、到期时间与趋势，支持状态筛选、排序与 CSV / JSON 导出；仅对可识别的订阅响应提取订阅地址、域名与订阅 ID，并记录解析后的节点数量与流量（上传 / 下载 / 总量）/ 到期信息，不保存节点内容、完整响应原文或订阅快照。支持多条件筛选、详情弹窗、24 小时 / 7 天趋势及按筛选条件的流式 CSV / JSON 导出。
- **访问控制**：支持 IP、CIDR、域名、订阅地址、订阅 ID、User-Agent 六类黑名单（永久 / 临时、自动封禁），以及按 IP 与订阅 ID 限流；反向代理可信列表可在后台配置，默认仅 `127.0.0.1,::1`。
- **多后端与自动切换**：权重轮询、优先最快，或按订阅 ID / 订阅地址 / 客户端 IP 固定后端；支持灰度试用、按错误类型重试与总等待上限、健康探测、连续失败暂停与试探恢复、手动暂停接新请求及权重建议。后端请求构建、Token 注入、探测契约与空节点重试识别抽象为适配器（当前内置 `subconverter` 适配器，数据库与 API 预留 `adapter` 字段），便于后续扩展其他后端类型。
- **内存结果缓存**：仅在内存中缓存成功转换结果，可配置有效期、条数上限、单条大小与“全部后端失败时返回旧缓存”；相同并发请求自动合并，响应带 `x-subgate-cache` 与 `x-subgate-attempts`。
- **节点脱敏模式（后端隔离）**：开启后网关代拉真实订阅并在内存生成请求级假订阅（统一为仅含 `proxies:` 的 Clash YAML，链接输入先解析为 Clash 节点，SS 插件选项与 VMess 链接后缀不透传敏感值，转发后端时剥离 `Referer` 等请求头），后端只拉取假回调地址 `/__sg/f/<token>`、只看到假节点与假 URL；返回后按 Clash / Surge / QuanX / Base64 等目标格式本地还原真实节点并立即销毁假数据；后台「节点脱敏」页实时查看当前阶段、活跃任务与最近记录（仅内存，不落库）；点击任务在弹窗中查看 Git 对比风格的脱敏明细与还原校验（红色 `-` 后端看到的假值 / 绿色 `+` 网关本地还原的脱敏预览，含类别、首字符提示、长度、出现次数、还原次数与校验状态，完整值不展示）；界面不展示原理演示，脱敏流程与限制见 [docs/development.md](docs/development.md)。
- **订阅聚合（私有分发）**：后台「订阅」分类新增「订阅源」与「聚合分组」页面，面向单人部署自用：添加机场订阅（支持按订阅设置 User-Agent、备注、启停，自动抓取并解析 Clash YAML / Sing-box / Base64 节点列表等常见格式，记录节点数、流量与到期时间，默认每 360 分钟（6 小时）自动刷新，可在「订阅源」页右上角修改默认刷新间隔，也可为单个订阅源设置自定义分钟间隔（最小 1 分钟），并手动刷新单个或全部及查看失败原因）；把多个订阅源组合为聚合分组，按节点名称关键词包含 / 排除过滤（自动跳过剩余流量、到期提示等说明节点，重名自动追加序号），可选自动生成香港 / 台湾 / 日本 / 新加坡 / 美国 / 韩国 / 英国 / 德国等 Clash 策略组与「节点选择 / 自动选择」，生成仅维护者使用的私有订阅链接 `/agg/<token>`（公开端口，仅 `GET`/`HEAD`，输出 Clash / Mihomo YAML，不包含订阅源地址与管理信息，节点按客户端订阅所需字段正常包含连接信息；后台可复制路径或重置 token，停用、未知 token 或关闭「更多设置 → 公开服务 → 聚合订阅」时返回 404）。公开页与 `/api/public/config` 不显示任何聚合入口或订阅信息，聚合完全作为维护者自用的订阅转发能力。
- **转换规则编写、发布与导出**：后台「转换 → 转换规则」支持新建规则方案，配置策略组（`select` / `url-test` / `fallback` / `load-balance`，成员 / 正则、测速地址、间隔、超时、容差）、规则集引用（`classical` / `domain` / `ipcidr`，`text` / `yaml`，URL 与更新间隔）与分流规则；分流规则采用无限画布工作台编辑（详见 docs/GUIDE.md）：纵向上到下连接「流量进入」、规则卡片与兜底规则；桌面端自动填满主内容区剩余高度并提供全屏模式（Esc 退出），支持平移 / 缩放 / 节点拖动 / 适应画布 / 自动整理，可拖动连线调整下游规则顺序，重叠节点点击或右键即置顶；右键规则卡片或画布空白处可打开快捷菜单（规则卡片：编辑、上移 / 下移、复制规则与规则文本、编辑目标策略组、删除；画布：添加规则、补齐兜底规则、粘贴规则、撤销 / 重做、适应画布、自动整理与语法速查），触摸端长按规则卡片或画布同样弹出快捷菜单且不遮挡输入框原生菜单；左侧栏集中新手向导与规则模板、策略组、规则集引用和命中测试，右侧属性面板按常用 / 全部类型编辑规则并实时预览（匹配方式与目标策略均为下拉选择，未定义目标会提示），策略组改名自动同步规则与成员引用；支持撤销 / 重做、画布 / 源码模式切换与校验问题定位，基本信息、启停、公开展示、发布地址与导出集中在「方案与发布」弹窗。支持校验（规则语法、CIDR / 端口 / ASN、策略组与规则集引用、`MATCH` / `FINAL` 兜底与提示）、按草稿顺序的域名 / IP 命中测试、INI / YAML / LIST 预览。草稿保存与发布分离：发布生成只读快照并递增版本，支持下线、重置发布令牌与复制地址；发布后提供 `/rules/<token>.ini`（可用作 `/sub?config=` 的 subconverter 外部配置，包含 `custom_proxy_group` 与 `ruleset`，`RULE-SET` 转为规则集 URL）、`/rules/<token>.yaml`（Clash / Mihomo rule-provider）与 `/rules/<token>.list`（纯文本规则列表），并在勾选「展示在公开页」后自动出现在公开页远程配置「本站规则」分组；支持导出 JSON / INI / YAML / LIST；导入支持本页导出的 JSON 备份、subconverter INI 外部配置（如 CM / ACL4SSR，含 custom_proxy_group、ruleset / surge_ruleset、[] 内联规则、相对规则集地址与 !!import: 片段远程展开）、Clash / Mihomo YAML 配置（proxy-groups / rule-providers / rules）或远程配置 URL（经安全出站校验抓取），自动解析策略组、规则集引用与规则，缺少兜底规则或策略组名仅空格 / 大小写不同时自动修复并提示；记录拉取次数与操作审计。
- **内置转换器托管（仅 Docker）**：自动连接本机 Docker socket，内置社区增强版 `asdlokj1qpi23/subconverter` 镜像（v0.9.9 系列，支持 Sing-box / Clash Meta 及 anytls、mieru、hysteria2、tuic 等新协议；允许自定义标签与 `docker.1ms.run/` 等镜像前缀，如 `docker.1ms.run/asdlokj1qpi23/subconverter:latest`）；实例名原样用作容器名与托管后端名，支持蓝绿更新与回滚、自动更新检查、运行日志，以及实例级网络、静态 IP、挂载、端口、DNS、Hosts、环境变量与重启策略。
- **告警与运维**：独立「通知」页配置通用 Webhook（后端熔断与恢复、全池不可用）并可发送测试告警；提供配置导入导出、管理员操作记录、存储占用查看与分类清理、Prometheus `/metrics`（仅管理端口，需登录）与 GHCR 版本检查。
- **管理后台**：Vue 3 + TypeScript + Tailwind CSS v4 + Element Plus 扁平化控制台；支持亮 / 暗 / 跟随系统主题、移动端适配、可访问表单、字段级校验、站点名称与图标自定义、版本信息弹窗与构建期静态资源内嵌。

---

## 界面预览

默认跟随系统主题，也可在顶栏切换亮 / 暗主题。截图由本地演示实例生成，订阅地址、域名、IP 与节点信息均为虚拟示例。

### 桌面端

| 公开入口 · 亮色（默认） | 公开入口 · 暗色 |
| --- | --- |
| ![公开入口 · 亮色](docs/screenshots/zh/desktop/portal-light.png) | ![公开入口 · 暗色](docs/screenshots/zh/desktop/portal-dark.png) |

| 概览 | 请求日志 |
| --- | --- |
| ![概览](docs/screenshots/zh/desktop/overview.png) | ![请求日志](docs/screenshots/zh/desktop/logs.png) |

| 订阅 | 后端 |
| --- | --- |
| ![订阅](docs/screenshots/zh/desktop/subscriptions.png) | ![后端](docs/screenshots/zh/desktop/backends.png) |

| 设置 | 通知 |
| --- | --- |
| ![设置](docs/screenshots/zh/desktop/settings.png) | ![通知](docs/screenshots/zh/desktop/notifications.png) |

| 系统 | 黑名单 |
| --- | --- |
| ![系统](docs/screenshots/zh/desktop/system.png) | ![黑名单](docs/screenshots/zh/desktop/blacklist.png) |

| 登录 | 转换器 |
| --- | --- |
| ![登录](docs/screenshots/zh/desktop/login.png) | ![转换器](docs/screenshots/zh/desktop/converters.png) |

| 公开服务配置 · 亮色 | 公开服务配置 · 暗色 |
| --- | --- |
| ![公开服务配置 · 亮色](docs/screenshots/zh/desktop/public-page-light.png) | ![公开服务配置 · 暗色](docs/screenshots/zh/desktop/public-page-dark.png) |

### 移动端

> 按 390×844 视口（2x）截取，覆盖公开入口、主要控制台页面与登录。

| 公开入口 · 亮色 | 公开入口 · 暗色 |
| --- | --- |
| ![移动端公开入口 · 亮色](docs/screenshots/zh/mobile/portal-light.png) | ![移动端公开入口 · 暗色](docs/screenshots/zh/mobile/portal-dark.png) |

| 概览 | 请求日志 | 订阅 |
| --- | --- | --- |
| ![移动端概览](docs/screenshots/zh/mobile/overview.png) | ![移动端请求日志](docs/screenshots/zh/mobile/logs.png) | ![移动端订阅](docs/screenshots/zh/mobile/subscriptions.png) |

| 后端 | 设置 | 登录 |
| --- | --- | --- |
| ![移动端后端](docs/screenshots/zh/mobile/backends.png) | ![移动端设置](docs/screenshots/zh/mobile/settings.png) | ![移动端登录](docs/screenshots/zh/mobile/login.png) |

| 移动端公开服务配置 · 亮色 | 移动端公开服务配置 · 暗色 |
| --- | --- |
| ![移动端公开服务配置 · 亮色](docs/screenshots/zh/mobile/public-page-light.png) | ![移动端公开服务配置 · 暗色](docs/screenshots/zh/mobile/public-page-dark.png) |

---

## 快速开始

需要 Docker Compose v2（生产部署，镜像仅支持 `linux/arm64`）；从源码开发另需 Bun ≥1.3.14 与 Rust stable（edition 2024）。如需支持其他操作系统平台或 CPU 架构（例如 `linux/amd64`、`linux/arm/v7`），欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 提交需求。

### Docker Compose（推荐）

```bash
docker compose up -d

# 未设置 ADMIN_PASSWORD 时默认管理密码为 `password`，首次登录后请立即修改
```

启动后：

- 公开订阅转换页：`http://<host>:27100/`（固定使用本站 `/sub`，可生成本站短链 `/d/<code>`）
- 订阅转换入口：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅宿主机回环可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server`）
- 管理密码：未设置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，首次登录后请在「安全与维护 → 管理密码」修改（启动日志与后台会持续提醒）。
- 首次启动后端列表为空：在「转换器」页安装托管转换器，或在「后端」页添加外部 subconverter / Subgate 后端。

`docker-compose.yml` 默认以读写（rw）权限挂载本机 Docker socket（`/var/run/docker.sock`），启动后自动检测连接并识别容器网络。挂载 Docker socket 等同宿主机 root 权限，仅应在可信环境使用；不需要时删除该挂载，或改用受限 `docker-socket-proxy` 加固层（`docker-compose.managed.yml`）。完整的 `docker run`、DPanel 部署、环境变量默认值、忘记密码重置与升级方式见 [docs/DEPLOY.md](docs/DEPLOY.md)。

### 源码开发

```bash
bun install --frozen-lockfile
bun run dev      # 同时启动 Vite 与 Rust 后端；开发模式默认管理密码为 pw
```

启动后本机与局域网均可访问：公开页 `http://127.0.0.1:27100/` 或 `http://<本机局域网 IP>:27100/`，管理后台 `http://127.0.0.1:27101/admin/` 或 `http://<本机局域网 IP>:27101/admin/`（管理端口按访问 Host 跳转到 Vite 热更新，公开页由 27100 反向代理到公开页 Vite 热更新）。修改 `src/web/**` 或 `src/public/**` 后页面会实时更新，修改 `server/**` 等后端源码会自动重建并重启后端，无需手动构建或重启开发进程。开发模式默认管理密码为 `pw`，在共享局域网使用前请设置 `ADMIN_PASSWORD`；如需仅本机回环访问，可设置 `ADMIN_HOST=127.0.0.1`。

完整的开发环境、命令与检查闸门见 [docs/development.md](docs/development.md)。

---

## 浏览器支持

管理后台与公开订阅转换页使用 Vite 构建，编译目标为 `es2022`：

| 浏览器 | 最低版本 |
| --- | --- |
| Chrome / Edge | 94 |
| Firefox | 93 |
| Safari | 15.4 |

不支持 Internet Explorer。

---

## 文档

**使用与部署**

| 文档 | 内容 |
| --- | --- |
| [docs/GUIDE.md](docs/GUIDE.md) | 功能、环境变量、分配与缓存、后台页面、管理 API、指标与告警、数据存储、转换器托管 |
| [docs/DEPLOY.md](docs/DEPLOY.md) | 生产部署：Docker Compose、`docker run`、DPanel、镜像默认值、升级与安全边界 |
| [docs/operations.md](docs/operations.md) | 镜像发布、日期版本规则、容器更新、转换器托管运维、GitHub 仓库与工作流 |

**开发**

| 文档 | 内容 |
| --- | --- |
| [docs/development.md](docs/development.md) | 开发入口：环境、命令、检查闸门、目录与改哪里、构建与发版 |
| [AGENTS.md](AGENTS.md) | 硬规则：分支与提交规范、界面验收基线、GitHub Actions 与发布规则 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 贡献指南 |
| [SECURITY.md](SECURITY.md) | 安全策略、支持范围与漏洞报告方式 |

全部文档统一索引在 [docs/README.md](docs/README.md)。

---

## 参与贡献

欢迎贡献，动手前请先读 [CONTRIBUTING.md](CONTRIBUTING.md)。

- 问题反馈与功能建议：使用 [issue 模板](.github/ISSUE_TEMPLATE)。
- 提交 PR：日常改动在 `dev` 分支进行，合并到 `main` 通过 Pull Request 完成，并确保 `bun run check`、`bun run check:rust` 与 `bun run test` 全部通过。
- 安全漏洞：按 [SECURITY.md](SECURITY.md) 私下报告，不要开公开 issue。

---

## 免责声明

本项目是独立设计并实现的订阅转换防护网关与运维控制台，并非任何现有管理面板、订阅转换网关或前端模板的衍生版本。文档中提及 subconverter 仅指可对接的兼容转换器协议与引擎镜像，与 [tindy2013/subconverter](https://github.com/tindy2013/subconverter) 上游作者及 `asdlokj1qpi23/subconverter` 等社区镜像维护者无隶属、无背书关系。

- **合规使用**：请在遵守所在国家或地区法律法规的前提下使用本项目，严禁任何违法用途。
- **风险自担**：因使用本项目导致的账号封禁、服务中断、数据丢失或其他直接或间接损失，作者不承担任何责任。
- **独立主体**：以本项目名义或基于本项目开展的任何活动，均与本项目及开发者无关；由此产生的一切纠纷、损失与法律责任，由实施方自行承担。
- **安全边界**：管理后台、数据库文件与挂载 Docker socket 均具备敏感权限，请仅在可信环境使用并按 [SECURITY.md](SECURITY.md) 的建议部署。
- **上游版权**：`subconverter` 及第三方依赖的版权与许可归各自作者所有，详见 [NOTICE](NOTICE)。

---

## 版本与许可

- 版本号采用纯日期格式：发布为 `YYYY.MM.DD`（同一天再次发布自动递增 `.1`、`.2`…），开发构建为 `YYYY.MM.DD+dev`；界面、`/api/admin/me` 与公网 `/version` 使用同一版本号。
- 合并到 `main` 且改动涉及镜像构建输入后，由 [.github/workflows/publish-image.yml](.github/workflows/publish-image.yml) 自动运行检查与测试，并发布 `ghcr.io/geekmus/subgate` 的 `linux/arm64` 镜像；发布与版本规则见 [docs/operations.md](docs/operations.md)。
- 本项目使用 [MIT](LICENSE) 许可证，允许包括商业使用在内的任何用途，具体权利义务以该许可证为准；第三方依赖与 `subconverter` 名称归属见 [NOTICE](NOTICE)。

---

## Star 历史

<a href="https://star-history.com/#geekMus/subgate&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=geekMus/subgate&type=Date" />
 </picture>
</a>

---

<div align="center">

**如果这个项目对你有帮助，欢迎点个 Star ⭐**

</div>
