# 文档索引

本目录是 Subgate 的全部使用、部署、运维与开发文档。按目标选择入口即可。

| 你的目标 | 从这里开始 |
| --- | --- |
| 第一次了解项目 | 根目录 [README](../README.md)（[English](../README_EN.md)） |
| 部署上线 | [DEPLOY.md](./DEPLOY.md) |
| 查功能、配置与管理 API | [GUIDE.md](./GUIDE.md) |
| 改代码 | [development.md](./development.md) |
| 发版、更新与工作流 | [operations.md](./operations.md) |
| 分支、提交与发布硬规则 | [AGENTS.md](../AGENTS.md) |

## 使用与部署

| 文档 | 内容 |
| --- | --- |
| [DEPLOY.md](./DEPLOY.md) | 生产部署：镜像与架构、Docker Compose、`docker run`、DPanel / Portainer、反向代理与安全边界、升级回滚 |
| [GUIDE.md](./GUIDE.md) | 使用与配置指南：端口与端点、环境变量、路由与缓存、后台页面、公告与 Markdown、规则中心、管理 API、指标、存储与转换器托管 |
| [RULE_ENGINE.md](./RULE_ENGINE.md) | 规则编排与规则引擎：社区写法、静态分组删除、动态移除策略组、设计原则与后续方向 |
| [STAR_GATE.md](./STAR_GATE.md) | GitHub Star 验证：Device Flow、作者自动豁免、配置项、数据边界与门禁接入方式 |
| [operations.md](./operations.md) | 运维与发布：日期版本、四架构镜像发布、容器更新、托管转换器运维、分支规则与 GitHub Actions |

## 开发与协作

| 文档 | 内容 |
| --- | --- |
| [development.md](./development.md) | 开发入口：环境、启动、命令与闸门、前端约定、目录、实现要点、改动落点与发布 |
| [../AGENTS.md](../AGENTS.md) | 硬规则：分支与提交、界面验收基线、GitHub Actions 与发布规则 |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | 贡献流程、提交前检查与 PR 要求 |
| [../SECURITY.md](../SECURITY.md) | 安全边界、支持范围与漏洞报告方式 |
| [../.github/PULL_REQUEST_TEMPLATE.md](../.github/PULL_REQUEST_TEMPLATE.md) | Pull Request 描述模板 |
| [../.github/ISSUE_TEMPLATE](../.github/ISSUE_TEMPLATE) | Bug、功能建议与使用问题模板 |

## 其它资源

| 资源 | 内容 |
| --- | --- |
| [screenshots](./screenshots) | README 使用的桌面端与移动端界面截图（演示数据均为虚拟值） |
| [.env.example](../.env.example) | 环境变量示例与默认值说明 |
| [docker-compose.yml](../docker-compose.yml) / [docker-compose.managed.yml](../docker-compose.managed.yml) | 基础部署与受限 `docker-socket-proxy` 加固层配置 |
| [LICENSE](../LICENSE) / [NOTICE](../NOTICE) | 许可证与第三方归属 |

> 文档中的命令、端口与默认值以仓库当前实现为准；修改环境变量、API、数据库、Docker 或工作流时，请同步更新对应文档。
