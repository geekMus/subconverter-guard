# 贡献指南

原则：**日常改动在 `dev` 完成，保持提交聚焦，先过检查再提 PR。** 详细环境与约定见 [docs/development.md](docs/development.md) 与 [AGENTS.md](AGENTS.md)。

## 1. 分支与提交

- 长期分支仅保留 `main`（受保护发布分支，仅 PR 合入）与 `dev`（开发主线）；不要直接向 `main` 提交或新增长期分支。
- 提交信息采用中文 Conventional Commits：`type(scope): 中文描述`（常用 `feat`/`fix`/`refactor`/`docs`/`test`/`ci`/`chore`）。破坏性变更在正文写明 `BREAKING CHANGE:`。

## 2. 提交前检查

以下三项全部通过后再提交：

```bash
bun run check
bun run check:rust
bun run test
```

若涉及界面改动，须在桌面（≥1024px）、平板（640–1023px）、手机（≤639px）及亮/暗主题下实测布局与交互，确认移动端非文本操作不会触发输入框聚焦。

## 3. 文档同步

| 改动内容 | 需同步更新 |
| --- | --- |
| 环境变量或默认配置 | `.env.example`、`docs/GUIDE.md` |
| API、数据库或核心行为 | `docs/GUIDE.md`、`README.md`、`README_EN.md` 及对应测试 |
| Docker、发布或版本规则 | `docs/DEPLOY.md`、`docs/operations.md`、`README.md`、`README_EN.md` |
| GitHub Actions | `AGENTS.md`、`docs/operations.md`，并跑 `bun run check:workflows` |

## 4. 提 PR

从最新 `dev` 开发，补充回归测试，按 [PR 模板](.github/PULL_REQUEST_TEMPLATE.md) 如实说明变更、验证结果（视觉改动附截图）与未验证项。安全漏洞请按 [SECURITY.md](SECURITY.md) 私密报告。
