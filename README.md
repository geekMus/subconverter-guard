<p align="center">
  <img src="src/web/assets/brand-mark.svg" width="96" height="96" alt="Subgate logo">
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

**中文** | [English](README_EN.md)

</div>

---

Subgate 位于客户端与 `subconverter` 之间，单进程双端口运行：公网端口只暴露转换接口与公开页，管理端口独立提供后台、API 与指标；所有运行配置存放在 SQLite，前端静态资源编译期嵌入，单容器即可部署。支持中英双语与亮/暗主题。

## 核心功能

- **双端口隔离**：公网口（默认 `27100`）仅提供 `/sub`、兼容转换路径、短链 `/d/<code>`、聚合订阅 `/agg/<token>`、公开页、`/version` 与 `/healthz`；管理口（默认 `27101`）仅监听后台、`/api/admin/*` 与 `/metrics`。各公开服务可独立开关。
- **防护与审计**：六类黑名单（IP / CIDR / 域名 / 订阅链接 / 订阅 ID / UA）、按 IP 与订阅 ID 限流、自动封禁、可信代理 IP 解析、统一 SSRF 出站防护；完整请求日志与订阅统计（不保存节点内容与响应正文）。
- **多后端与缓存**：权重轮询、最快优先、按订阅/IP 固定后端、灰度试用、错误重试、熔断恢复与权重建议；内存缓存支持并发合并与全池故障旧缓存回退；支持另一台 Subgate 级联（深度上限 16）。
- **节点脱敏**：网关代拉真实订阅并生成请求级假订阅回调 `/__sg/f/<token>`，后端不可见真实节点，返回后本地还原并销毁；残留假值失败关闭（502）。
- **订阅聚合**：管理订阅源（批量导入、并发刷新、节点查看、流量/到期展示）与聚合分组（过滤、去重、排序、自动按地区重命名、实时预览），输出私有 `/agg/<token>` 订阅（自动识别客户端格式，支持 `?raw=1` 与导出覆盖规则）。
- **规则中心与检验**：可视化编辑/校验/预览/发布规则（内置可恢复的默认增强规则），支持静态删组、Clash/Mihomo 动态地区分组与移除策略组；后台与公开页共用结构化规则检验报告。
- **公开页与公告**：轻量单页转换器（短链优先、二维码、一键导入、自定义默认命名模板），后台支持安全 Markdown 公告与 Reka UI 时间窗调度。
- **隐私脱敏与 Star 验证**：订阅地址等敏感字段通过 `db.key`（AES-256-GCM）加密落库；管理端默认保留域名打码，完成内置零配置 GitHub Star（Device Flow）验证后方可关闭脱敏。
- **托管转换器（仅 Docker）**：对接 Docker API 一键安装、蓝绿更新、回滚、自动检查更新与自定义容器配置（网络/挂载/DNS/Hosts/环境变量）。
- **运维与安全**：Argon2 密码、可选 TOTP 两步验证（开启后禁用密码 Bearer）、Prometheus `/metrics`、告警 Webhook、配置导入导出、存储清理与 GHCR 版本检测。

## 界面预览

### 桌面端

| | |
| --- | --- |
| <img src="docs/screenshots/zh/desktop/portal-light.png" width="520" alt="公开页 · 亮色"><br>公开页 · 亮色 | <img src="docs/screenshots/zh/desktop/portal-dark.png" width="520" alt="公开页 · 暗色"><br>公开页 · 暗色 |
| <img src="docs/screenshots/zh/desktop/overview.png" width="520" alt="运行概览"><br>运行概览 | <img src="docs/screenshots/zh/desktop/logs.png" width="520" alt="请求日志"><br>请求日志 |
| <img src="docs/screenshots/zh/desktop/subscriptions.png" width="520" alt="订阅统计"><br>订阅统计 | <img src="docs/screenshots/zh/desktop/aggregates.png" width="520" alt="聚合分组"><br>聚合分组 |
| <img src="docs/screenshots/zh/desktop/backends.png" width="520" alt="后端池"><br>后端池 | <img src="docs/screenshots/zh/desktop/converters.png" width="520" alt="托管转换器"><br>托管转换器 |
| <img src="docs/screenshots/zh/desktop/rules.png" width="520" alt="规则管理"><br>规则管理 | <img src="docs/screenshots/zh/desktop/nodemask.png" width="520" alt="节点脱敏"><br>节点脱敏 |
| <img src="docs/screenshots/zh/desktop/settings.png" width="520" alt="防护与日志"><br>防护与日志 | <img src="docs/screenshots/zh/desktop/blacklist.png" width="520" alt="黑名单"><br>黑名单 |
| <img src="docs/screenshots/zh/desktop/public-page-light.png" width="520" alt="公开服务配置 · 亮色"><br>公开服务配置 · 亮色 | <img src="docs/screenshots/zh/desktop/public-page-dark.png" width="520" alt="公开服务配置 · 暗色"><br>公开服务配置 · 暗色 |
| <img src="docs/screenshots/zh/desktop/system.png" width="520" alt="系统与安全维护"><br>系统与安全维护 | <img src="docs/screenshots/zh/desktop/login.png" width="520" alt="登录"><br>登录 |

### 移动端

| <img src="docs/screenshots/zh/mobile/portal-light.png" width="150" alt="公开页 · 亮色"><br>公开页 · 亮色 | <img src="docs/screenshots/zh/mobile/portal-dark.png" width="150" alt="公开页 · 暗色"><br>公开页 · 暗色 | <img src="docs/screenshots/zh/mobile/overview.png" width="150" alt="运行概览"><br>运行概览 | <img src="docs/screenshots/zh/mobile/logs.png" width="150" alt="请求日志"><br>请求日志 |
| --- | --- | --- | --- |
| <img src="docs/screenshots/zh/mobile/aggregates.png" width="150" alt="聚合分组"><br>聚合分组 | <img src="docs/screenshots/zh/mobile/rules.png" width="150" alt="规则管理"><br>规则管理 | <img src="docs/screenshots/zh/mobile/backends.png" width="150" alt="后端池"><br>后端池 | <img src="docs/screenshots/zh/mobile/login.png" width="150" alt="登录"><br>登录 |


## 快速开始

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即在「系统 → 安全与维护」修改）。

### Docker Compose（推荐）

```bash
docker compose up -d
```

- 公开页：`http://<host>:27100/`
- 转换入口：`http://<host>:27100/sub?target=clash&url=...`
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅回环，远程建议 SSH 端口转发）

首次启动后端池为空，请登录后台在「托管转换器」安装或「后端池」手动添加。默认挂载 `docker.sock`（等同宿主机 root 权限），不需要时请移除或叠加 `docker-compose.managed.yml` 使用受限代理。详见 [docs/DEPLOY.md](docs/DEPLOY.md)。

### 源码开发

需 Bun ≥ 1.3.14 与 Rust stable（edition 2024）：

```bash
bun install --frozen-lockfile
bun run dev   # 开发模式默认管理密码：pw
```

详见 [docs/development.md](docs/development.md)。

## 镜像与兼容性

- **镜像**：`ghcr.io/geekmus/subgate:latest`（按 `Asia/Shanghai` 日期打标 `YYYY.MM.DD[.N]`）
- **架构**：`linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`（无 QEMU）
- **浏览器**：Chrome / Edge 94+、Firefox 93+、Safari 15.4+

## 文档

| 文档 | 说明 |
| --- | --- |
| [docs/DEPLOY.md](docs/DEPLOY.md) | 生产部署、Docker Compose / `docker run`、OpenClash Fake-IP、反代与升级回滚 |
| [docs/GUIDE.md](docs/GUIDE.md) | 端口与端点、环境变量、功能配置、管理 API、指标与备份迁移 |
| [docs/RULE_ENGINE.md](docs/RULE_ENGINE.md) | 规则分层模型、静态删组与动态策略组后处理 |
| [docs/STAR_GATE.md](docs/STAR_GATE.md) | GitHub Star 验证、订阅地址加密与打码规则 |
| [docs/operations.md](docs/operations.md) | 镜像发布、容器更新、托管转换器运维与 GitHub Actions |
| [docs/development.md](docs/development.md) | 本地开发、命令闸门、前端约定与目录结构 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 贡献流程、提交规范与 PR 要求 |
| [SECURITY.md](SECURITY.md) | 安全边界与漏洞报告方式 |

完整索引见 [docs/README.md](docs/README.md)。

## 免责声明与许可

Subgate 为独立实现的网关与控制台，与 `subconverter` 上游及社区镜像维护者无隶属关系。请合规使用，管理端口、数据库与 Docker socket 仅限可信环境。本项目采用 [MIT](LICENSE) 许可，第三方归属见 [NOTICE](NOTICE)。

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
