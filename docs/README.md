# 文档索引

## 使用与部署

| 文档 | 内容 |
| --- | --- |
| [../README.md](../README.md)（[English](../README_EN.md)） | 项目简介、核心功能与快速开始 |
| [DEPLOY.md](./DEPLOY.md) | 生产部署、Docker Compose / `docker run`、OpenClash Fake-IP、反代边界与升级回滚 |
| [GUIDE.md](./GUIDE.md) | 端口与端点、环境变量、功能配置、管理 API、指标与备份迁移 |
| [RULE_ENGINE.md](./RULE_ENGINE.md) | 规则分层模型、静态删组与动态策略组后处理 |
| [STAR_GATE.md](./STAR_GATE.md) | GitHub Star 验证、订阅地址加密与打码规则 |
| [operations.md](./operations.md) | 日期版本、四架构镜像发布、容器更新、托管转换器运维与 GitHub Actions |

## 开发与协作

| 文档 | 内容 |
| --- | --- |
| [development.md](./development.md) | 开发环境、命令闸门、前端约定、目录结构与核心模块 |
| [../AGENTS.md](../AGENTS.md) | 分支、提交、界面验收与工作流硬规则 |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | 贡献流程与 PR 要求 |
| [../SECURITY.md](../SECURITY.md) | 安全边界与漏洞报告 |

## 其它文件

- [.env.example](../.env.example)：环境变量示例
- [docker-compose.yml](../docker-compose.yml) / [docker-compose.managed.yml](../docker-compose.managed.yml)：基础部署与 `docker-socket-proxy` 加固层
- [cm-acl-rule-configs.json](./cm-acl-rule-configs.json)：可选批量导入的 CM / ACL 静态规则包
- [LICENSE](../LICENSE) / [NOTICE](../NOTICE)：许可证与第三方归属
