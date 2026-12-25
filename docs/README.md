# 文档索引

本目录所有文档的一览。

- 第一次接触项目：读根目录 [README](../README.md)（[English](../README_EN.md)）。
- 要部署上线：从 [DEPLOY.md](./DEPLOY.md) 开始。
- 要查功能与配置：直接看 [GUIDE.md](./GUIDE.md)。
- 要改代码：从 [development.md](./development.md) 开始。

---

## 使用与部署

| 文档 | 内容 |
| --- | --- |
| [DEPLOY.md](./DEPLOY.md) | 生产部署：Docker Compose、`docker run`、DPanel / Portainer、镜像默认值、升级回滚与安全边界 |
| [GUIDE.md](./GUIDE.md) | **使用与配置指南**：端口与公开接口、环境变量、分配与缓存、后台页面、公告与 Markdown、预设规则恢复、管理 API、指标告警、数据存储与转换器托管 |
| [operations.md](./operations.md) | 运维与发布：日期版本规则、GHCR 镜像发布、容器更新、转换器托管运维、GitHub 仓库与工作流 |

## 开发

| 文档 | 内容 |
| --- | --- |
| [development.md](./development.md) | **开发入口**：环境、命令、检查闸门、目录与边界、改哪里、构建与发版 |

## 协作规范

| 文档 | 内容 |
| --- | --- |
| [../AGENTS.md](../AGENTS.md) | 硬规则：分支与提交规范、界面验收基线、GitHub Actions 与发布规则 |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | 人类贡献者指南 |
| [../SECURITY.md](../SECURITY.md) | 安全策略、支持范围与漏洞报告方式 |
| [../.github/PULL_REQUEST_TEMPLATE.md](../.github/PULL_REQUEST_TEMPLATE.md) | Pull Request 描述模板 |
| [../.github/ISSUE_TEMPLATE](../.github/ISSUE_TEMPLATE) | Bug、功能建议与使用问题模板 |

> 其它根目录文档：[README（中文）](../README.md)、[README（English）](../README_EN.md)、[LICENSE](../LICENSE)、[NOTICE](../NOTICE)。

## 其它资源

| 资源 | 内容 |
| --- | --- |
| [screenshots](./screenshots) | README 使用的桌面端与移动端界面截图（演示数据均为虚拟值） |
| [.env.example](../.env.example) | 环境变量示例与默认值说明 |
| [docker-compose.yml](../docker-compose.yml) / [docker-compose.managed.yml](../docker-compose.managed.yml) | 基础部署与受限 `docker-socket-proxy` 加固层配置 |
