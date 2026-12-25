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

技术栈：Rust（Axum + Tokio + rusqlite）+ Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Reka UI + markdown-it / md-editor-v3 + Bun ≥1.3.14

界面与接口文案支持中文 / 英文双语，默认中文；公开页与后台顶栏可切换语言并本地持久化，服务端按 `Accept-Language` 返回对应语言的错误与提示字段。

**中文** | [English](README_EN.md)

</div>

---

## 特性

- **双端口隔离**：公网入口（默认 `27100`）只提供兼容公开接口、本地 `/version`、`/healthz`、公开页、本站短链与私有聚合订阅；管理后台、`/api/admin/*` 与 `/metrics` 只监听 `127.0.0.1:27101`（可配置），在公网端口一律 404 / 403。公开页、订阅转换接口、短链与聚合订阅四项服务可分别启停，关闭后对应入口统一返回 404，数据与配置保留。
- **公开页**：独立轻量 Vue 3 页面，亮 / 暗主题、顶部「订阅转换 / 规则检验」切换。转换页为单列卡片（转换表单 + 结果卡），结果优先展示隐藏原始链接的短链；高级设置默认折叠，按「节点与命名 / 连接与订阅 / 客户端兼容」分区，每个字段带「?」帮助；生成类型按主流客户端 / 其他客户端 / 节点链接格式分组。规则检验页异步加载，与后台共用工作台与报告：规则来源默认留空，可选公开页中的规则配置、直接输入规则地址或上传规则文件后自动检验；报告弹窗桌面居中、移动端近满屏（保留 12px 边距、头尾固定、内容滚动）。页面顶部可展示后台「公告」页发布的通知：重要 / 提醒 / 信息 / 成功四种级别，可设置生效与结束时间，同一时间最多展示 3 条并可展开其余；访客关闭后按内容指纹记忆，内容或级别再次修改会重新提醒。正文按安全 Markdown 渲染（标题、列表、引用、代码、表格、图片与链接），链接在新标签页打开，原始 HTML 不会被执行。页面同时注入不影响布局的只读版权归属信息。
- **公告与 Markdown**：后台「系统 → 公告」支持新建、编辑、启停、删除、级别、生效 / 结束时间窗与公开页预览；最多 20 条，标题上限 120 字符、正文上限 4000 字符，不可关闭的公告必须设置结束时间。正文使用 md-editor-v3 编辑器与实时预览，桌面保留完整工具栏，手机 / 平板只保留预览与目录，避免点击工具栏自动聚焦输入框；时间选择使用 Reka UI 日历与小时 / 分钟选择器，不引入原生日期输入框。公告保存在 `settings.announcements`，公开接口只下发启用且在时间窗内的项目，并按重要 / 提醒 / 信息 / 成功排序。
- **兼容公开接口与上游适配**：转发 `/sub`、`/convert`、`/getprofile`、`/getruleset`、`/render`、`/sub2clashr`、`/surge2clash`、`/qx-rewrite`、`/qx-script` 等路径并支持 CORS 预检；浏览器 UA 自动替换为 Clash Verge Rev，上游返回 `400 No nodes were found!` 时最多重试 3 次；上游 Token 由服务端注入。可把另一台 Subgate 直接加为后端（有限层级级联，内部转发深度上限 16 层）。上游管理路径（`/readconf` 等）不提供入口，公网端口返回 403。
- **规则管理与规则检验**：后台「转换 → 规则管理」统一管理规则，规则以 `dynamicRules` 持久化，每条保存来源、静态条目 / 策略组、独立动态后处理方案与发布状态；预置可编辑、可删除的「CM 动态增强规则」（基于 CM / ACL4SSR Online Full CF 做动态增强），删除后可在规则库点击「恢复预设规则」找回：缺失时按模板重建，存在时重置模板并重新加入规则配置；旧版本名称会自动迁移且不覆盖用户自定义名称。规则名称与规则配置名称上限均为 200 字符。新建规则可从规则配置或外部地址解析草稿，编辑静态条目与动态能力，实时校验并预览 Clash / FlClash 效果，发布后由 `/__sg/rules/<id>.ini` 按需动态渲染（ETag / 304），可选择同时加入规则配置。「转换 → 规则检验」不区分内部 / 外部模式：可从规则库或规则配置选择、填写外部地址、上传或粘贴内容（≤1 MB），输出能力画像、中国大陆分流模式、地区分流、目标角色与流量、策略组结构与逐条明细，结论全部由后端结构化分析生成。后台与公开页共用同一套检验组件。
- **动态地区分组**：按统一 ISO 3166-1 国家词表（250 个条目，含国旗与中英文名、城市 / 机场码别名）只为本次订阅中实际存在节点的国家生成地区组，清理模板遗留的空地区组与选择器引用；「♻️ 自动选择」仅由动态地区组构成，存在未识别节点时才生成「🌐 其他节点」兜底组。节点名无法判断地区时可按服务器 IP 归属地补位（DNS 与结果缓存、并发与超时上限、CDN / Anycast 自动忽略、名称或归属地优先），结果按策略指纹参与缓存，并在内存中保留最近 24 条聚合诊断（不含节点名与地址）。
- **网络设置**：后台「系统 → 网络设置」提供「系统代理 / 直连 / 代理」三种出口方式，切换时平滑展开。系统代理跟随 `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` / `NO_PROXY`；直连忽略所有代理；代理模式填写固定地址（http / https / socks5 / socks5h，可含认证信息）与可选绕过列表（域名、子域、IP、CIDR）。保存后立即重建连接池，项目自身发起的全部外部 HTTP(S) 请求统一按该模式出站；回环、内网、本地域名、绕过项与 Docker 内部通信始终直连。「检测出口」用尚未保存的模式与地址访问固定 IP 回显服务，只取公网出口 IP，并用内置归属地能力显示国家 / 地区 / 城市与运营商，同时列出系统代理环境变量；不探测业务站点。
- **请求审计与订阅识别**：记录真实客户端 IP 与归属地、User-Agent、`target`、完整请求地址、实际后端、每次尝试、自动切换与缓存状态并实时推送；「订阅统计」汇总每个订阅的请求次数、节点数、流量使用、到期时间与趋势，支持筛选与排序。仅从可识别的订阅响应中提取订阅链接、域名与订阅 ID 及流量 / 到期摘要，不保存节点内容、完整响应或订阅快照。
- **访问控制**：IP、CIDR、域名、订阅链接、订阅 ID、User-Agent 六类黑名单（永久 / 临时、自动封禁）与按 IP、订阅 ID 的限流；反向代理可信列表默认仅 `127.0.0.1,::1`。
- **多后端与结果缓存**：权重轮询、优先最快，或按订阅 ID / 订阅链接 / 客户端 IP 固定后端；支持灰度试用、错误分类重试与总等待上限、健康探测、连续失败暂停与试探恢复、手动暂停接新请求及权重建议。后端请求构建、Token 注入与探测契约抽象为适配器（当前内置 `subconverter`）。成功结果仅缓存在内存，可配置有效期、条数、单条大小与「全部后端失败时返回旧缓存」，相同并发请求自动合并，响应带 `x-subgate-cache` 与 `x-subgate-attempts`。
- **节点脱敏模式**：开启后由网关代拉真实订阅，在内存生成请求级假订阅，后端只拉取 `/__sg/f/<token>` 并只看到假节点与假 URL；返回后按目标格式本地还原真实节点并立即销毁假数据。「节点脱敏」页实时查看活动阶段与最近任务，弹窗内以 Git 对比风格展示脱敏明细与还原校验（不展示完整值）。
- **订阅聚合（私有分发）**：管理「订阅源」与「聚合分组」：订阅源支持单源 User-Agent、备注、启停、自动刷新（默认 360 分钟，可按源自定义，最小 1 分钟）与失败原因；聚合分组按节点名包含 / 排除过滤（自动跳过流量、到期等说明节点，重名追加序号），可自动生成常见地区策略组与节点选择 / 自动选择，输出仅维护者使用的私有订阅 `/agg/<token>`（Clash / Mihomo YAML，公开页不显示任何聚合信息）。
- **内置转换器托管（仅 Docker）**：自动连接本机 Docker socket，内置社区增强版 `asdlokj1qpi23/subconverter`（支持 Sing-box / Clash Meta 与 anytls、mieru、hysteria2、tuic 等新协议，可使用自定义标签与镜像前缀），支持蓝绿更新与回滚、自动更新检查、运行日志，以及实例级网络、静态 IP、挂载、端口、DNS、Hosts、环境变量与重启策略。
- **告警与运维**：独立「告警通知」页配置通用 Webhook（后端熔断与恢复、全池不可用）并发送测试；提供配置导入导出、管理员操作记录、存储占用查看与分类清理、Prometheus `/metrics`（仅管理端口且需登录）与 GHCR 版本检查。
- **管理后台**：Vue 3 + TypeScript + Tailwind CSS v4 + Element Plus + Reka UI 扁平化控制台；公告正文使用 md-editor-v3 Markdown 编辑器，时间选择使用 Reka UI 日历与时间选择器；支持亮 / 暗 / 跟随系统主题、桌面 / 平板 / 手机适配、字段级校验、站点名称与图标自定义、版本信息弹窗，以及构建期静态资源内嵌。

---

## 界面预览

默认跟随系统主题，也可在顶栏切换亮 / 暗主题。截图由本地演示实例生成，订阅链接、域名、IP 与节点信息均为虚拟示例。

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

---

## 快速开始

需要 Docker Compose v2（生产部署，镜像由 buildx 生成 `linux/amd64`（x86_64）/ `linux/arm64` / `linux/386`（32 位 x86）/ `linux/arm/v7` 多架构清单，`docker pull` 会自动选择）；从源码开发另需 Bun ≥1.3.14 与 Rust stable（edition 2024）。如仍需 `linux/arm/v6` 等其他架构，欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 反馈。

### Docker Compose（推荐）

```bash
docker compose up -d

# 未设置 ADMIN_PASSWORD 时默认管理密码为 `password`，首次登录后请立即修改
```

启动后：

- 公开页：`http://<host>:27100/`（固定使用本站 `/sub`，可生成本站短链 `/d/<code>`）
- 订阅转换入口：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅宿主机回环可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server`）
- 管理密码：未设置 `ADMIN_PASSWORD` 时使用固定初始密码，首次登录后请在「安全与维护 → 管理密码」修改（启动日志与后台会持续提醒）。
- 首次启动后端列表为空：在「托管转换器」页安装托管转换器，或在「后端池」页添加外部 subconverter / Subgate 后端。

`docker-compose.yml` 默认以读写（rw）权限挂载本机 Docker socket，启动后自动检测连接并识别容器网络。挂载 Docker socket 等同宿主机 root 权限，仅应在可信环境使用；不需要时删除该挂载，或改用受限 `docker-socket-proxy` 加固层（`docker-compose.managed.yml`）。完整的 `docker run`、DPanel 部署、默认值与升级方式见 [docs/DEPLOY.md](docs/DEPLOY.md)。

### 源码开发

```bash
bun install --frozen-lockfile
bun run dev      # 同时启动 Vite 与 Rust 后端；开发模式默认管理密码为 pw
```

启动后本机与局域网均可访问：公开页 `http://127.0.0.1:27100/`、管理后台 `http://127.0.0.1:27101/admin/`（管理端口按访问 Host 跳转到 Vite 热更新，公开页由 27100 反向代理到公开页 Vite 热更新）。修改 `src/web/**`、`src/public/**` 或 `server/**` 后自动热更新或重建重启。开发模式默认管理密码为 `pw`，共享局域网使用前请设置 `ADMIN_PASSWORD`；如需仅本机回环访问，可设置 `ADMIN_HOST=127.0.0.1`。完整环境、命令与检查闸门见 [docs/development.md](docs/development.md)。

---

## 浏览器支持

管理后台与公开页使用 Vite 构建，编译目标为 `es2022`：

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
| [docs/GUIDE.md](docs/GUIDE.md) | 功能、环境变量、分配与缓存、后台页面、公告与 Markdown、管理 API、指标与告警、数据存储、转换器托管 |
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
- 合并到 `main` 且改动涉及镜像构建输入后，由 [.github/workflows/publish-image.yml](.github/workflows/publish-image.yml) 自动运行检查与测试，并发布 `ghcr.io/geekmus/subgate` 的 `linux/amd64` / `linux/arm64` / `linux/386` / `linux/arm/v7` 多架构镜像（amd64 / arm64 使用原生 Runner，386 / armv7 用 Dockerfile.cross 交叉编译，不使用 QEMU）；发布与版本规则见 [docs/operations.md](docs/operations.md)。
- 本项目使用 [MIT](LICENSE) 许可证，允许包括商业使用在内的任何用途，具体权利义务以该许可证为准；第三方依赖与 `subconverter` 名称归属见 [NOTICE](NOTICE)。
