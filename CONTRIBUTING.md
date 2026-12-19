# 贡献指南

感谢关注 subconverter-guard。提交 Issue 或 Pull Request 前，请先阅读 [使用与配置指南](docs/GUIDE.md)、[开发指南](docs/development.md) 与 [AGENTS.md](AGENTS.md)。

## 分支与提交

- 当前长期保留的分支只有 `main` 与 `dev`：日常开发与文档/工作流改动在 `dev` 进行，`main` 只通过 Pull Request 合入。
- 功能与修复请尽量拆分为目的明确的提交，提交信息使用中文并遵循 Conventional Commits，例如 `fix(proxy): 修复上游超时切换逻辑`。
- 不要提交密码、Token、Cookie、真实订阅地址、生产数据或个人信息。
- 不要提交 `target/`、`dist/`、`node_modules/` 或本地验收脚本产生的临时文件。

## 开发环境

需要：

- [Bun](https://bun.sh/) `>=1.3.14`（安装前端依赖与执行脚本）
- Rust stable（支持 edition 2024；构建后端）
- Docker 可选，用于验证镜像行为，不是运行静态检查的前提

安装依赖并执行检查：

```bash
bun install --frozen-lockfile
bun run check
bun run test
```

`bun run check` 会校验 GitHub Actions 工作流规则、执行 Vue 类型检查并构建前端；`bun run test` 会运行 Rust 单元测试。前端构建产物是编译 Rust 的必需前置。当前项目没有前端单元测试与覆盖率门槛，这一状态如需改变应先与维护者确认。

## 提交 Pull Request 的流程

1. 从最新 `dev` 开始修改，保持改动聚焦。
2. 为修复或新增逻辑补充回归测试；面向用户的行为变化同步更新文档与界面文案。
3. 提交前运行 `bun run check` 与 `bun run test`，并在 PR 中如实报告结果与未验证事项。
4. 使用 Pull Request 模板说明问题背景、实现方案、测试结果与兼容性影响。
5. 维护者通过 PR 将改动合入 `main`；合并后工作流会自动把最新 `main` 同步回 `dev`。

维护者可能要求补充测试、拆分过大的改动或调整设计。提交 PR 不代表一定会被接受或合并。

## 文档与配置同步

修改以下内容时必须同步更新相关文档：

- 环境变量或默认配置：`.env.example`、README、`docs/GUIDE.md`
- API、数据库结构或行为语义：`docs/GUIDE.md` 与相关测试
- Docker、发布或版本规则：README、`docs/operations.md`、`docs/GUIDE.md`
- GitHub Actions：`AGENTS.md` 与 `docs/operations.md`，并运行 `bun run check:workflows`
