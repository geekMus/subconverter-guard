<div align="center">

# Subgate

**在 subconverter 兼容协议之上独立实现的订阅转换防护网关与运维控制台。**

[![Quality Checks](https://img.shields.io/github/actions/workflow/status/geekMus/subgate/quality-checks.yml?branch=dev&style=flat-square&label=quality%20checks)](https://github.com/geekMus/subgate/actions/workflows/quality-checks.yml)
[![Docker Image](https://img.shields.io/badge/ghcr.io-geekmus%2Fsubgate-2496ed?style=flat-square&logo=docker&logoColor=white)](https://github.com/geekMus/subgate/pkgs/container/subgate)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)
[![Architecture](https://img.shields.io/badge/arch-linux%2Farm64-6b7280?style=flat-square&logo=linux&logoColor=white)](#docker-compose推荐)
[![Rust](https://img.shields.io/badge/Rust-edition%202024-ce422b?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue](https://img.shields.io/badge/Vue-3-42b883?style=flat-square&logo=vue.js&logoColor=white)](https://vuejs.org)
[![TypeScript](https://img.shields.io/badge/TypeScript-6-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org)
[![Bun](https://img.shields.io/badge/Bun-1.3-f472b6?style=flat-square&logo=bun&logoColor=white)](https://bun.sh)

技术栈：Rust（Axum + Tokio + rusqlite）+ Vue 3 + TypeScript + Vite 7 + Tailwind CSS v4 + Element Plus + Bun 1.3

**中文** | [English](README_EN.md)

</div>

---

## 特性

- **双端口隔离**：公网转换入口（`HOST:PORT`，默认 `27100`）只提供 subconverter 兼容公开只读接口、本地生成的 `/version`、`/healthz` 与极简公开入口页；管理后台、`/api/admin/*` 与 `/metrics` 仅监听 `127.0.0.1:27101`（可配置），在公网端口一律 404 / 403。
- **兼容公开接口与上游适配**：转发 `/sub`、`/convert`、`/getprofile`、`/getruleset`、`/render` 等公开路径并支持 CORS 预检；浏览器 UA 自动替换为 Clash Verge Rev UA，上游返回 `400 No nodes were found!` 时自动重试最多 3 次；上游 Token 由服务端注入，`/readconf` 等管理路径仅管理员可在后台逐后端触发。
- **请求审计与订阅识别**：记录真实客户端 IP 与归属地（公网地址并发查询多个公共来源并加权投票合并，结果缓存 30 天）、User-Agent、`target`、完整请求地址（协议、主机、路径与查询参数；仅在开启反向代理 IP 透传时采信转发头）、实际后端、每次尝试、自动切换与缓存状态，实时推送到后台；列表与详情均可查看并复制完整请求地址。仅当后端返回可识别订阅配置时提取订阅地址、域名、订阅 ID、节点数量、流量与到期时间。支持多条件筛选（含请求地址关键词）、详情弹窗、近 24 小时 / 7 天趋势以及按当前筛选条件全量流式导出 CSV / JSON（含 `request_url` 列；CSV 单元格对表格公式起始字符加前缀防护）。
- **黑名单与访问控制**：支持 IP、IP 网段（CIDR）、域名（含子域）、订阅地址、订阅 ID、User-Agent 六类规则，永久或临时加入黑名单、自动封禁、按 IP 与订阅 ID 限流；可信反向代理 IP / CIDR 在后台配置，默认只信任 `127.0.0.1,::1`。
- **多后端与自动切换**：按权重轮询、优先最快后端，或按订阅 ID / 订阅地址 / 客户端 IP 固定使用同一后端；支持灰度试用、按错误类型重试与总等待上限、健康探测、连续失败自动暂停与试探恢复、手动暂停接新请求以及指标权重建议。
- **内存结果缓存**：只在内存中缓存成功转换结果，可配置有效期、最多条数、单条最大体积以及“全部后端出错时返回旧缓存”；相同请求并发合并，响应带 `x-subgate-cache` 与 `x-subgate-attempts` 响应头。
- **订阅快照与变更对比**：自动保存被确认为订阅的原始响应（gzip 压缩，配置 `SUBGATE_SECRET_KEY` 时额外使用 AES-256-GCM 加密），解析节点列表并与上一版本对比新增 / 移除 / 变更节点，支持历史快照切换、下载、删除与 Webhook 告警。
- **内置转换器托管（仅 Docker）**：自动连接本机 Docker socket，仅支持从官方 `tindy2013/subconverter` 镜像安装与托管；支持蓝绿更新与回滚、自动更新检查、运行日志，以及实例级网络、静态 IP、挂载、端口、DNS、Hosts、环境变量与重启策略配置，自动登记为受保护的托管后端。
- **告警与运维**：独立「通知」页配置 generic / Feishu / WeCom / Telegram Webhook（后端熔断与恢复、全池不可用、订阅到期与流量、订阅节点变更）并可发送测试告警；提供配置导入导出、管理员操作记录、存储占用查看与分类清理、Prometheus `/metrics`（仅管理端口，需登录）与 GHCR 版本检查。
- **管理后台**：Vue 3 + TypeScript + Tailwind CSS v4 + Element Plus，扁平化控制台布局；支持亮 / 暗主题与跟随系统（文字与语义色满足 WCAG AA 对比度）、移动端适配、弹窗与表单可访问名称、字段级校验、站点名称与图标自定义、版本信息弹窗与构建期静态资源内嵌。

---

## 界面预览

默认跟随系统主题（系统为亮色时呈现亮色界面），也可在顶栏手动切换亮 / 暗。截图由本地演示实例生成，订阅地址、域名、IP 与节点信息均为虚拟示例。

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

### 移动端

> 移动端与桌面端分开呈现：按 390×844 视口（2x）截取，覆盖公开入口、主要控制台页面与登录。

| 公开入口 · 亮色 | 公开入口 · 暗色 |
| --- | --- |
| ![移动端公开入口 · 亮色](docs/screenshots/zh/mobile/portal-light.png) | ![移动端公开入口 · 暗色](docs/screenshots/zh/mobile/portal-dark.png) |

| 概览 | 请求日志 | 订阅 |
| --- | --- | --- |
| ![移动端概览](docs/screenshots/zh/mobile/overview.png) | ![移动端请求日志](docs/screenshots/zh/mobile/logs.png) | ![移动端订阅](docs/screenshots/zh/mobile/subscriptions.png) |

| 后端 | 设置 | 登录 |
| --- | --- | --- |
| ![移动端后端](docs/screenshots/zh/mobile/backends.png) | ![移动端设置](docs/screenshots/zh/mobile/settings.png) | ![移动端登录](docs/screenshots/zh/mobile/login.png) |

---

## 快速开始

需要 Docker Compose v2（生产部署，镜像仅支持 `linux/arm64`）；从源码开发另需 Bun 1.3+ 与 Rust stable（edition 2024）。如需支持其他操作系统平台或 CPU 架构（例如 `linux/amd64`、`linux/arm/v7` 等），欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 提交 issue 反馈需求。

### Docker Compose（推荐）

```bash
docker compose up -d

# 未设置 ADMIN_PASSWORD 时默认管理密码为 `password`，首次登录后请立即修改
```

启动后：

- 订阅转换入口：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅宿主机回环可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server`）
- 管理密码：未设置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，首次登录后请立即在「系统 → 管理密码」中修改（启动日志与后台会持续提醒）。
- 首次启动后端列表为空：登录后台在「转换器」页安装托管转换器，或在「后端」页添加外部 subconverter 后端。

`docker-compose.yml` 默认以读写（rw）权限挂载本机 Docker socket（`/var/run/docker.sock`），启动后会自动检测并连接，默认容器网络也自动识别；挂载 Docker socket 等同宿主机 root 权限，仅应在可信环境使用，不需要时删除该挂载或改用受限 `docker-socket-proxy` 加固层。完整的 `docker run`、DPanel 部署、环境变量默认值、忘记密码重置与升级方式见 [docs/DEPLOY.md](docs/DEPLOY.md)。

### 源码开发

```bash
bun install --frozen-lockfile
bun run dev      # 同时启动 Vite 与 Rust 后端；开发模式默认管理密码为 pw
```

完整的开发环境、命令与检查闸门见 [docs/development.md](docs/development.md)。

---

## 浏览器支持

管理后台使用 Vite 构建，编译目标为 `es2022`：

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
| [docs/DEPLOY.md](docs/DEPLOY.md) | 生产部署：Docker Compose、`docker run`、DPanel 面板、镜像默认值、升级与安全边界 |
| [docs/operations.md](docs/operations.md) | 镜像发布、日期版本规则、容器更新、转换器托管运维、GitHub 仓库与工作流 |

**开发**

| 文档 | 内容 |
| --- | --- |
| [docs/development.md](docs/development.md) | 开发入口：环境、命令、检查闸门、目录与改哪里、构建与发版 |
| [AGENTS.md](AGENTS.md) | 硬规则：分支与提交规范、界面验收基线、GitHub Actions 与发布规则 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 人类贡献者指南 |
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

本项目是独立设计并实现的订阅转换防护网关与运维控制台，并非任何现有管理面板、订阅转换网关或前端模板的衍生版本。文档中提及 subconverter 仅指可对接的兼容转换器协议与引擎镜像，与 [tindy2013/subconverter](https://github.com/tindy2013/subconverter) 上游作者无隶属、无背书关系。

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
