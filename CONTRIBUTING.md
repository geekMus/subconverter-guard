# 贡献指南

感谢你愿意为 Subgate 做贡献。
本文面向人类贡献者，只讲**怎么参与**；环境、命令、闸门、目录约定统一放在 [docs/development.md](docs/development.md)，不在两处重复。

一句话原则：**日常改动在 `dev` 完成，保持变更聚焦，先过检查再提 PR。**

---

## 先读这三份

| 文档 | 为什么读 |
| --- | --- |
| [AGENTS.md](AGENTS.md) | 分支与提交规范、界面验收基线、GitHub Actions 与发布硬规则 |
| [docs/development.md](docs/development.md) | 环境、命令、检查闸门、目录与改哪里 |
| [docs/GUIDE.md](docs/GUIDE.md) | 功能、配置项、后台页面与管理 API 的行为语义 |

---

## 分支模型

| 分支 | 用途 |
| --- | --- |
| `main` | 受保护的发布分支，只接受通过 Pull Request 合入；合入后自动发布镜像并同步回 `dev` |
| `dev` | 日常开发主线；所有代码、文档、配置与工作流改动都在 `dev` 进行 |

不要直接向 `main` 提交，也不要创建、恢复或建议新增长期分支。开始修改前先同步 `dev` 最新内容，不要依赖旧对话中的文件内容或 SHA。

---

## 提交信息

格式：`type(scope): 中文描述`，遵循 Conventional Commits。

```text
feat(ui): 支持站点品牌自定义
fix(proxy): 修复上游超时切换逻辑
docs: 按参考项目风格重构全部文档
chore(docker): 调整镜像构建参数
```

常用 type：`feat`、`fix`、`refactor`、`style`、`perf`、`docs`、`test`、`build`、`ci`、`chore`。

一个提交只做一件事；改行为要同步改文档，放在同一个提交里；涉及破坏性变更时在正文补充 `BREAKING CHANGE:`。

---

## 提交前

跑完 [docs/development.md 第 3 节](docs/development.md#3-提交前必须过闸门) 里的三项必过闸门：

```bash
bun run check
bun run check:rust
bun run test
```

**红了不要提交。** CI 会在推送到 `dev` 与 PR 上重跑全部闸门，PR 必须全绿。因环境限制确实无法运行的项目，必须在 PR 中如实说明，不能声称已通过。

---

## 视觉改动的验收

项目当前没有前端单元测试框架，视觉改动靠真实渲染验收：

- 桌面（≥1024px）、平板（640–1023px）、手机（≤639px）以及短视口都要检查；
- 亮 / 暗主题至少各看一眼，并覆盖受影响的弹窗与关键交互；
- 检查表格高度、弹窗大小、元素挤压、布局间距、对齐与功能分布等验收基线（见 [AGENTS.md](AGENTS.md)）；
- 完成类型检查与构建不等于界面验证通过；未验证项需在 PR 与回复中如实说明。

---

## 工具链版本约束

- **Bun ≥1.3.14**：`package.json` 的 `engines` 约束，用于安装依赖与运行脚本。
- **Rust stable（edition 2024）**：后端使用 2024 edition；请使用支持该 edition 的稳定版工具链。
- **`dist/web` 不能缺失**：`rust-embed` 在编译期嵌入该目录；干净检出后先执行 `bun run build:web`（或 `bun run check`），再运行 `cargo test` / `cargo build --release`。

---

## 提交 PR

1. 从最新 `dev` 开始修改，保持改动聚焦；
2. 为修复或新增逻辑补充回归测试，面向用户的行为变化同步更新文档与界面文案；
3. 跑完闸门，并在 PR 中如实报告结果与未验证事项；
4. 按 [PR 模板](.github/PULL_REQUEST_TEMPLATE.md) 说明问题背景、实现方案、测试结果与兼容性影响，视觉改动附截图；
5. 等待 CI 全绿与维护者 review；维护者通过 PR 将改动合入 `main`，合并后工作流会自动把最新 `main` 同步回 `dev`。

维护者可能要求补充测试、拆分过大的改动或调整设计。提交 PR 不代表一定会被接受或合并。

---

## 文档与配置同步

修改以下内容时必须同步更新相关文档：

| 改动 | 需要同步 |
| --- | --- |
| 环境变量或默认配置 | `.env.example`、`README.md`、`README_EN.md`、`docs/GUIDE.md` |
| API、数据库结构或行为语义 | `docs/GUIDE.md` 与相关测试 |
| Docker、发布或版本规则 | `README.md`、`README_EN.md`、`docs/DEPLOY.md`、`docs/operations.md`、`docs/GUIDE.md` |
| GitHub Actions | `AGENTS.md` 与 `docs/operations.md`，并运行 `bun run check:workflows` |
| 文档入口或新增文档 | `docs/README.md` 与根 `README.md` / `README_EN.md` 的文档表格 |

安全问题请按 [SECURITY.md](SECURITY.md) 私下报告，不要开公开 issue。
