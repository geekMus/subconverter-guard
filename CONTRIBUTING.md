# 贡献指南

感谢你愿意为 Subgate 做贡献。本文只说明如何参与；环境、命令、检查闸门与目录约定见 [docs/development.md](docs/development.md)。

一句话原则：**日常改动在 `dev` 完成，保持变更聚焦，先过检查再提 PR。**

---

## 先读这三份

| 文档 | 为什么读 |
| --- | --- |
| [AGENTS.md](AGENTS.md) | 分支与提交规范、界面验收基线、GitHub Actions 与发布硬规则 |
| [docs/development.md](docs/development.md) | 环境、命令、检查闸门、目录与改哪里 |
| [docs/GUIDE.md](docs/GUIDE.md) | 功能、配置、后台页面与管理 API 的行为语义 |

---

## 分支模型

| 分支 | 用途 |
| --- | --- |
| `main` | 受保护的发布分支，只接受 Pull Request 合入；合入后自动发布镜像并同步回 `dev` |
| `dev` | 日常开发主线；所有代码、文档、配置与工作流改动都在 `dev` 进行 |

不要直接向 `main` 提交，也不要创建、恢复或建议新增长期分支。开始修改前先同步 `dev` 最新内容，不要依赖旧对话中的文件内容或 SHA。

---

## 提交信息

格式：`type(scope): 中文描述`，遵循 Conventional Commits，例如 `feat(ui): 支持站点品牌自定义`、`fix(proxy): 修复上游超时切换逻辑`、`docs: 更新使用与配置指南`。

常用 type：`feat`、`fix`、`refactor`、`style`、`perf`、`docs`、`test`、`build`、`ci`、`chore`。一个提交只做一件事；改行为同步改文档并放在同一提交；涉及破坏性变更时在正文补充 `BREAKING CHANGE:`。

---

## 提交前

跑完 [docs/development.md 第 3 节](docs/development.md#3-提交前必须过闸门) 的三项必过闸门：

```bash
bun run check
bun run check:rust
bun run test
```

**未通过不要提交。** CI 会在推送 `dev` 与 PR 上重跑全部闸门，PR 必须全绿。因环境限制确实无法运行的项目，必须在 PR 中如实说明，不能声称已通过。工具链版本与构建前置（`dist/web`、`dist/public`）见 [docs/development.md](docs/development.md)。

---

## 视觉改动的验收

项目当前没有前端单元测试框架，视觉改动靠真实渲染验收：

- 检查桌面（≥1024px）、平板（640–1023px）、手机（≤639px）与短视口；
- 覆盖亮 / 暗主题、受影响弹窗与关键交互；
- 检查表格高度、弹窗大小、元素挤压、布局间距、对齐与功能分布（见 [AGENTS.md](AGENTS.md)）；
- 完成类型检查与构建不等同于界面验证通过；未验证项需在 PR 与回复中如实说明。

---

## 提交 PR

1. 从最新 `dev` 开始修改，保持改动聚焦；
2. 为修复或新增逻辑补充回归测试，面向用户的行为变化同步更新文档与界面文案；
3. 跑完闸门，并在 PR 中如实报告结果与未验证事项；
4. 按 [PR 模板](.github/PULL_REQUEST_TEMPLATE.md) 说明背景、方案、测试与兼容性影响，视觉改动附截图；
5. 等待 CI 全绿与维护者 review；维护者通过 PR 将改动合入 `main`，合并后工作流自动同步回 `dev`。

维护者可能要求补充测试、拆分过大的改动或调整设计；提交 PR 不代表一定会被接受或合并。

---

## 文档与配置同步

| 改动 | 需要同步 |
| --- | --- |
| 环境变量或默认配置 | `.env.example`、`README.md`、`README_EN.md`、`docs/GUIDE.md` |
| API、数据库结构或行为语义 | `docs/GUIDE.md` 与相关测试 |
| Docker、发布或版本规则 | `README.md`、`README_EN.md`、`docs/DEPLOY.md`、`docs/operations.md`、`docs/GUIDE.md` |
| GitHub Actions | `AGENTS.md` 与 `docs/operations.md`，并运行 `bun run check:workflows` |
| 文档入口或新增文档 | `docs/README.md` 与根 `README.md` / `README_EN.md` 的文档表格 |

安全问题请按 [SECURITY.md](SECURITY.md) 私下报告，不要开公开 issue。
