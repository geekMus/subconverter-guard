<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="104" height="104" alt="Subgate logo">
</p>

<h1 align="center">Subgate</h1>

<p align="center"><strong>独立实现的订阅转换防护网关与运维控制台，兼容 subconverter 协议。</strong></p>

<div align="center">

[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

技术栈：Rust（Axum + Tokio + rusqlite）+ Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Reka UI + markdown-it / md-editor-v3 + Bun ≥1.3.14

界面与接口文案支持中文 / 英文双语，默认中文；公开页与后台顶栏可切换语言并本地持久化，服务端按 `Accept-Language` 返回对应语言的错误与提示字段。

**中文** | [English](README_EN.md)

</div>

---

## 概述

Subgate 位于客户端与 subconverter 之间，负责鉴权前移、请求审计、访问控制、后端调度、缓存与结果保护；同时提供可直接使用的公开转换页、规则中心、公告与运维控制台。

- **单进程、双端口**：公网端口只提供兼容公开接口与公开页；管理后台、管理 API 与指标只监听管理端口。
- **配置即数据**：运行设置保存在 SQLite，后台修改即时生效；环境变量只作为初始默认值。
- **可单机部署**：一个二进制或一个容器即可运行，管理端与公开页静态资源在构建期嵌入。

## 核心能力

**网关与防护**

- **双端口隔离**：公网入口（默认 `27100`）只提供 `/sub`、兼容转换路径、短链、聚合订阅、公开页、`/version` 与 `/healthz`；管理后台、`/api/admin/*`、`/metrics` 与管理操作路径在公网端口返回 404 / 403。公开页、转换接口、短链与聚合订阅可独立启停。
- **兼容接口与上游适配**：转发 `/sub`、`/convert`、`/getprofile`、`/getruleset`、`/render`、`/sub2clashr`、`/surge2clash`、`/qx-rewrite`、`/qx-script` 并支持 CORS 预检；浏览器 UA 自动替换为 Clash Verge Rev，空节点响应最多重试 3 次，上游 Token 由服务端注入。另一台 Subgate 也可直接作为后端（有限级联，深度上限 16）。
- **审计与访问控制**：记录真实客户端 IP / 归属地、UA、目标、完整请求地址、实际后端、每次尝试、切换与缓存状态；支持 IP、CIDR、域名、订阅链接、订阅 ID、UA 六类黑名单，按 IP / 订阅 ID 限流与自动封禁。日志不保存节点内容与完整响应。
- **多后端与缓存**：权重轮询、优先最快、按订阅 / 客户端 IP 固定后端；支持灰度、错误分类重试、总等待预算、健康探测、熔断恢复、手动摘流与权重建议。成功结果仅缓存在内存，可配置 TTL、条数、单条大小与全池失败时的旧缓存回退；并发相同请求自动合并。
- **节点脱敏**：网关代拉真实订阅，在内存生成请求级假订阅，后端只能看到假节点与 `/__sg/f/<token>`；响应返回后本地还原并立即销毁假数据，任务页提供脱敏明细与还原校验。

**公开页、公告与 Markdown**

- **公开页**：独立轻量 Vue 3 页面，亮 / 暗主题；转换页为单列表单与结果卡，优先展示隐藏原始链接的短链，并提供二维码扫码与一键导入客户端（自动高亮所选客户端）；高级设置按「节点与命名 / 连接与订阅 / 客户端兼容」折叠分区；订阅文件默认名按「品牌-日期-时间」实时生成（模板可在「公开服务配置 → 站点品牌」修改）；规则检验按需加载，报告在桌面居中、移动端近满屏（12px 边距、头尾固定、内容滚动）。
- **公告**：后台「系统 → 公告」维护公开页顶部通知，支持重要 / 提醒 / 信息 / 成功四种级别、生效与结束时间、访客关闭、启停、删除与公开页预览。最多 20 条，标题 120 字符、正文 4000 字符；不可关闭的公告必须设置结束时间。公开页同一时间最多展示 3 条，其余可展开；访客关闭后按内容指纹记忆，内容或级别变化会重新提醒。
- **安全 Markdown**：公告正文支持标题、列表、引用、代码、表格、图片与链接；原始 HTML 不执行，链接只允许 http(s)、mailto、站内根路径与锚点，并统一带 `noopener noreferrer nofollow`。后台编辑器提供工具栏、实时预览、目录与字数统计；手机与触摸设备（≤639px 或粗指针）只保留预览与目录，避免点击工具栏触发输入法。
- **Reka UI 时间选择**：公告时间使用日历与小时 / 分钟选择器，不引入原生日期输入框；打开弹层、选择日期时间与确认都不会聚焦可编辑控件。

**规则中心**

- **规则管理**：规则以 `dynamicRules` 持久化，保存来源、静态条目 / 策略组、动态后处理方案与发布状态；可从规则配置或外部地址解析草稿，编辑、校验、预览 Clash / FlClash 并发布，可选择同时加入规则配置。
- **公开配置预设**：默认只保留内置动态规则；CM / ACL 预设规则包见 `docs/cm-acl-rule-configs.json`，在「公开服务配置 → 批量导入 → 从地址导入」填写主分支 raw 地址即可导入，也支持上传文件或粘贴 JSON。
- **预设规则**：内置「基于 CM_Online_Full_CF 动态增强规则」（ID `subgate-default`，静态基座来自 CM_Online_Full_CF / ACL4SSR Online Full CF，由网关做动态增强），可编辑、发布、删除。删除后可在规则库点击「恢复预设规则」找回：缺失时按模板重建，存在时重置模板并重新加入规则配置；旧版本名称自动迁移且不覆盖自定义名称。
- **策略组编排**：静态策略组可直接删除，引用规则可选择回退到原组首个成员、改为 DIRECT 或一并删除（FINAL / MATCH 始终保留），并自动清理其他选择器的成员引用；「动态能力」还支持按名称或 `*` 通配符在 Clash / Mihomo 输出中移除策略组，静态内容保持不变。
- **规则检验**：在「规则管理」中对单条规则执行结构化检验；公开页可从公开规则配置、外部地址或上传本地文件（≤1 MB）开始，输出能力画像、中国大陆分流、地区分流、目标角色、策略组与逐条明细；报告组件由后台与公开页共用。

**GitHub Star 验证与隐私保护**

- **默认强制保留域名打码**：概览高频订阅 ID、订阅统计（含 `subId` / `key` / `subUrls`）、请求日志（含 `subIds`、`matchedRuleValue` 与实时 SSE 流）、短链管理、聚合订阅源与 `url` / `sub_id` 黑名单（含配置导出）默认保留协议与域名，对订阅 ID、敏感路径段与参数值进行结构化打码（数据库始终通过 `db.key` + AES-256-GCM 完整加密存储）；统计、筛选与转换不受影响。
- **关闭脱敏需完成 Star 验证**：脱敏开关收拢在后台「系统 → 安全与维护 → GitHub Star」（「版本信息」弹窗提供快捷入口），默认开启；**关闭开关查看完整明文前必须先通过 GitHub Star 验证**（后端接口强制返回 `403` 校验，取消或解除验证后自动恢复打码）。
- **Device Flow 零 scope 与持久化**：仓库与 OAuth App 均由项目内置，自托管零配置；验证状态与加密令牌保存在 SQLite `star_sessions`（有效期一年），每天在后台异步单飞复核并区分 `401` 与 `403`/`429` 限流。
- **公开页页脚安全须知**：无论是否 Star，公开转换页底部页脚始终保留「安全与使用须知」常驻入口，点击弹出说明弹窗，提醒普通用户订阅链接与节点信息存在被记录或泄露的风险，请仅使用信任的服务或自建实例。
- **版本更新说明与脱敏反馈**：「版本信息」弹窗支持查看 GHCR 版本对比、GitHub Release 更新说明摘要，以及一键生成不含任何敏感信息的 GitHub Issue 反馈链接。

**运维**

- **动态地区分组**：按 ISO 3166-1 250 条词表只为实际存在的节点生成地区组，清理空组与选择器引用；自动选择组只由动态地区组构成，未识别节点才生成兜底组；支持服务器 IP 归属地补位、名称 / 归属地冲突策略与地区优先级。
- **网络设置与出站安全**：系统代理 / 直连 / 代理三种出口，支持 http / https / socks5 / socks5h 与认证、绕过列表；统一安全出站客户端过滤回环、私网、链路本地与云元数据地址，重定向逐跳校验。
- **订阅聚合**：维护订阅源（批量导入、并发刷新、节点查看、流量/到期可视化）与聚合分组（过滤、源名前缀、智能去重、排序、默认分流规则与实时预览），输出仅维护者可见的 `/agg/<token>` 匿名私有订阅（按 User-Agent 自动识别 Clash / Sing-Box / Shadowrocket / V2Ray；规则转换在后端服务内完成，不依赖 `PUBLIC_BASE_URL`，支持导出时临时覆盖规则或 `?raw=1` 直出、二维码、一键导入与订阅时间日志；可选的自动重命名会按「地区 + 序号 + 特性词」重写节点名（家宽 / 专线 / 高速等关键词从原名提取，机场名与倍率等丢弃）；输出文件名优先用可转 ASCII 的分组名，无法使用时回落到与公开页一致的默认命名）。
- **托管转换器（仅 Docker）**：连接本机 Docker socket，内置社区增强版 subconverter 镜像，支持蓝绿更新与回滚、自动更新检查、日志，以及实例级网络、静态 IP、挂载、端口、DNS、Hosts、环境变量与重启策略。
- **可观测与维护**：请求趋势、订阅统计、管理员操作记录、配置导入导出、存储清理、Prometheus `/metrics`（仅管理端口且需认证）、告警 Webhook 与 GHCR 版本检查。

## 界面预览

默认跟随系统主题，也可在顶栏切换亮 / 暗主题。截图来自本地演示实例，订阅链接、域名、IP 与节点信息均为虚拟值。

### 桌面端

| 公开入口 · 亮色（默认） | 公开入口 · 暗色 |
| --- | --- |
| ![公开入口 · 亮色](docs/screenshots/zh/desktop/portal-light.png) | ![公开入口 · 暗色](docs/screenshots/zh/desktop/portal-dark.png) |

| 概览 | 请求日志 |
| --- | --- |
| ![概览](docs/screenshots/zh/desktop/overview.png) | ![请求日志](docs/screenshots/zh/desktop/logs.png) |

| 订阅 | 后端池 |
| --- | --- |
| ![订阅](docs/screenshots/zh/desktop/subscriptions.png) | ![后端](docs/screenshots/zh/desktop/backends.png) |

| 防护与日志 | 告警通知 |
| --- | --- |
| ![设置](docs/screenshots/zh/desktop/settings.png) | ![通知](docs/screenshots/zh/desktop/notifications.png) |

| 系统 | 黑名单 |
| --- | --- |
| ![系统](docs/screenshots/zh/desktop/system.png) | ![黑名单](docs/screenshots/zh/desktop/blacklist.png) |

| 登录 | 托管转换器 |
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

| 后端池 | 防护与日志 | 登录 |
| --- | --- | --- |
| ![移动端后端](docs/screenshots/zh/mobile/backends.png) | ![移动端设置](docs/screenshots/zh/mobile/settings.png) | ![移动端登录](docs/screenshots/zh/mobile/login.png) |

| 移动端公开服务配置 · 亮色 | 移动端公开服务配置 · 暗色 |
| --- | --- |
| ![移动端公开服务配置 · 亮色](docs/screenshots/zh/mobile/public-page-light.png) | ![移动端公开服务配置 · 暗色](docs/screenshots/zh/mobile/public-page-dark.png) |

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即修改）。

## 快速开始

需要 Docker Compose v2；从源码开发另需 Bun ≥1.3.14 与 Rust stable（edition 2024）。

### Docker Compose（推荐）

```bash
docker compose up -d
```

启动后：

- 公开页：`http://<host>:27100/`
- 转换入口：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅回环，远程管理推荐 SSH 端口转发）
- 未设置 `ADMIN_PASSWORD` 时使用固定初始密码，首次登录后请立即在「安全与维护 → 管理密码」修改。
- 首次启动后端列表为空：安装托管转换器，或在「后端池」添加外部 subconverter / Subgate。

`docker-compose.yml` 默认以读写权限挂载 Docker socket；这等同宿主机 root 级 Docker 控制权，仅应在可信环境使用，不需要时删除该挂载或改用 `docker-compose.managed.yml` 的 `docker-socket-proxy` 加固层。完整部署与安全边界见 [docs/DEPLOY.md](docs/DEPLOY.md)。

### 源码开发

```bash
bun install --frozen-lockfile
bun run dev      # 开发模式默认管理密码：pw
```

公开页 `http://127.0.0.1:27100/`，管理后台 `http://127.0.0.1:27101/admin/`。修改 `src/web/**`、`src/public/**` 会热更新，修改 `server/**` 会自动重建并重启。共享局域网前请设置 `ADMIN_PASSWORD`；仅本机访问可设置 `ADMIN_HOST=127.0.0.1`。完整环境、命令与闸门见 [docs/development.md](docs/development.md)。

## 镜像与架构

`ghcr.io/geekmus/subgate` 由 buildx 生成多架构清单，`docker pull` 按宿主平台自动选择：

| 平台 | 适用设备 | 构建方式 |
| --- | --- | --- |
| `linux/amd64` | x86_64 服务器 / NAS / 云主机 | 原生 Runner |
| `linux/arm64` | ARM64 服务器 / 树莓派 4/5 | 原生 Runner |
| `linux/386` | 32 位 x86 | `Dockerfile.cross` 交叉编译 musl |
| `linux/arm/v7` | 32 位 ARM（树莓派 2/3 等） | `Dockerfile.cross` 交叉编译 musl |

不使用 QEMU。当前只发布到 GHCR；如需其他架构，请通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 反馈。

## 浏览器支持

管理后台与公开页编译目标为 `es2022`：

| 浏览器 | 最低版本 |
| --- | --- |
| Chrome / Edge | 94 |
| Firefox | 93 |
| Safari | 15.4 |

不支持 Internet Explorer。

## 文档

**使用与部署**

| 文档 | 内容 |
| --- | --- |
| [docs/GUIDE.md](docs/GUIDE.md) | 功能、环境变量、路由与缓存、后台页面、公告与 Markdown、规则中心、管理 API、指标、存储与转换器托管 |
| [docs/RULE_ENGINE.md](docs/RULE_ENGINE.md) | 规则编排与规则引擎：社区写法、静态分组删除、动态移除策略组与设计边界 |
| [docs/STAR_GATE.md](docs/STAR_GATE.md) | GitHub Star 验证：Device Flow、配置项、数据边界与门禁接入 |
| [docs/DEPLOY.md](docs/DEPLOY.md) | 生产部署：Compose、`docker run`、DPanel / Portainer、镜像默认值、升级回滚与安全边界 |
| [docs/operations.md](docs/operations.md) | 镜像发布、日期版本、容器更新、转换器运维、分支规则与 GitHub Actions |

**开发与协作**

| 文档 | 内容 |
| --- | --- |
| [docs/development.md](docs/development.md) | 环境、启动、命令与闸门、目录、实现要点、改动落点与发布 |
| [AGENTS.md](AGENTS.md) | 分支与提交规范、界面验收基线、GitHub Actions 与发布硬规则 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 贡献流程、提交前检查与 PR 要求 |
| [SECURITY.md](SECURITY.md) | 安全边界、漏洞报告与支持范围 |

全部文档索引见 [docs/README.md](docs/README.md)。

## 贡献与安全

- 日常改动在 `dev` 进行，通过 Pull Request 合入 `main`；提交前跑 `bun run check`、`bun run check:rust`、`bun run test`。
- 问题与建议使用 [issue 模板](.github/ISSUE_TEMPLATE)；安全问题请按 [SECURITY.md](SECURITY.md) 私下报告，不要开公开 issue。
- 不要提交密码、Token、Cookie、真实订阅链接、生产数据或个人信息。

## 免责声明

本项目是独立设计并实现的订阅转换防护网关与运维控制台，并非任何现有管理面板、订阅转换网关或前端模板的衍生版本。文档中提及 subconverter 仅指可对接的兼容协议与引擎镜像，与 [tindy2013/subconverter](https://github.com/tindy2013/subconverter) 上游作者及社区镜像维护者无隶属、无背书关系。

- **合规使用**：请遵守所在国家或地区法律法规，严禁违法用途。
- **风险自担**：因使用本项目导致的账号封禁、服务中断、数据丢失或其他损失，作者不承担责任。
- **安全边界**：管理后台、数据库与 Docker socket 均具备敏感权限，请仅在可信环境使用并参考 [SECURITY.md](SECURITY.md) 与 [docs/DEPLOY.md](docs/DEPLOY.md)。

## 版本与许可

- 版本采用日期格式：发布为 `YYYY.MM.DD`，同日递增 `.1`、`.2`；开发构建为 `YYYY.MM.DD+dev`。界面、`/api/admin/me` 与 `/version` 使用同一版本号。
- 合并到 `main` 且涉及镜像构建输入时，由 [publish-image.yml](.github/workflows/publish-image.yml) 自动检查、测试并发布 `ghcr.io/geekmus/subgate` 的四架构镜像；PR 阶段由 [build-image.yml](.github/workflows/build-image.yml) 以同一矩阵只构建不推送。
- 本项目使用 [MIT](LICENSE) 许可证；第三方依赖与 `subconverter` 名称归属见 [NOTICE](NOTICE)。
