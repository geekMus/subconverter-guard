# Agent 工作约定

本文件是本仓库自动化代理必须遵守的项目级指令。开始任何任务前先阅读本文件；修改 GitHub Actions 前还必须检查 [docs/operations.md](docs/operations.md) 和现有工作流；若两者不一致，以本文件的强制规则为准并及时修正文档。

## Git 分支与工作流程

- **长期硬规则：本项目所有代码、文档、配置与工作流的新增和修改，只能直接在 `dev` 分支进行。** 每次任务默认以 `dev` 为唯一工作分支；不得切换到 `main` 或其他分支开展工作，不得向 `main` 直接提交或推送，也不得创建其他长期工作分支。`main` 仅作为受保护的发布分支，通过 GitHub Pull Request 合入；必要时可以只读查看 `main` 以进行比较。
- 每次开始工作前，先读取或拉取 `dev` 的最新内容，再基于最新版本分析和修改；不要依赖旧对话中的文件内容或 SHA。
- 当前长期保留的分支只有 `main` 和 `dev`。除非维护者明确要求，不要创建、恢复或建议新增长期分支。
- 修改前检查现有实现，尽量做最小、完整的变更；完成后检查实际文件内容，并报告提交结果、验证情况和未验证事项。

## 提交规范

- **每次任务完成后必须直接提交，不需要再询问维护者**，除非维护者在当前任务中明确要求暂不提交。
- 只提交本次任务实际改动的文件，不要顺手提交无关改动、构建产物、`target/`、`dist/`、`node_modules/` 或 `target/bench/` 下的临时文件。
- 提交信息使用中文描述，并遵循 Conventional Commits 格式：

  ```
  <type>(<scope>): <中文简要描述>

  <可选正文：说明改动动机、关键取舍或影响范围>
  ```

- `<type>` 使用常见取值：`feat`、`fix`、`refactor`、`style`、`perf`、`docs`、`test`、`build`、`ci`、`chore`。`<scope>` 可选。
- 一次提交聚焦一个完整变更；涉及破坏性变更时在正文补充 `BREAKING CHANGE:`。
- 提交前必须完成本文件要求的验证（`bun run check`、`bun run test`）；因环境限制确实无法运行的项目，必须在回复中如实说明，不能声称已通过。

## 代码结构与验证约定

- Rust 后端位于 `server/`，前端位于 `src/web/`，前后端共享类型位于 `src/shared/`，工具脚本位于 `scripts/`，文档位于 `docs/`。
- Rust 单元测试当前以内联 `#[cfg(test)]` 模块为主；新增集成测试时放在 `server/tests/`。前端当前未配置独立单元测试框架；如需引入，先与维护者确认并同步更新 `package.json`、文档和 CI。不要为了凑覆盖率阈值删除或跳过已有测试。
- 前端构建产物 `dist/web` 与 `dist/public` 是编译 Rust 的必需前置：`rust-embed` 会在编译期嵌入这两个目录。在干净检出中先执行 `bun install --frozen-lockfile && bun run build:web`，再执行 `cargo test` 或 `cargo build --release`。
- `src/shared/types.ts` 与后端返回模型变更必须前后端同步；版本信息链路（`build.rs` → `server/app.rs` / `server/admin.rs` → `src/web/project.ts` / `App.vue` / `LoginView.vue`）修改时必须保持一致并更新相关测试。
- 界面修改完成后，除类型检查与构建外，应尽量使用真实浏览器或现有验收脚本验证实际渲染、控制台输出与关键交互；只完成类型检查不等于界面验证通过。
- 修改环境变量、配置项、API、数据库结构、Docker 部署或 GitHub Actions 时，必须同步更新 README、docs 与 `.env.example` 等相关文档。
- 不要将密码、Token、Cookie、真实订阅地址、生产数据或个人信息写入代码、测试快照、日志或提交记录。

### 界面迭代重点与验收基线

后台界面迭代必须把以下维度作为固定检查项持续推进，而不是一次性修复：

- **表格与卡片高度**：桌面与平板列表页表格卡片自适应填充剩余视口高度，表头固定、数据超出时由表格内容区滚动、分页栏固定可见；数据较少时不再强制保留固定行数空白，短视口下允许主内容区整体滚动。弹窗内表格按内容自然高度滚动。移动端卡片高度随内容自适应，使用紧凑信息行而非固定高度网格。
- **面板与弹窗高度**：公开页远程配置等分栏列表面板按视口高度伸展（桌面 `clamp(480px, calc(100dvh - 280px), 720px)`，平板/手机约 60–68dvh），不要写死小高度；操作记录等弹窗内容区填满可用高度，列表和日志区在内部滚动，手机端保留足够高度。概览趋势图与后端池在平板/手机分别保持至少 280/300px 与 220px 高度，趋势图不缩到 200px 左右。
- **弹窗大小**：按内容场景选择合适尺寸；移动端不超出视口，头部与底部操作区固定、内容区滚动，表格弹窗保留足够的表格高度并能顺畅滚动。
- **元素挤压**：控件、标签、按钮与文本之间保持统一间距和合理触控面积，不出现叠压、贴边、截断成孤字或操作按钮样式不一致；手机端列表行内次要操作按场景收拢为图标按钮或紧凑文字按钮，同时保留 `title` / `aria-label`，主操作保留文字；公开页远程配置在移动端/平板单列布局中分组与规则名称完整换行显示、标签另起一行、默认项横幅展示完整名称，操作区保留「设为默认 / 编辑 / 删除」文字与排序图标；手机端页面级交互控件不低于 34–36px，卡片底部操作不低于 36px。
- **布局间距**：卡片内边距、区块间距、工具栏与表格间距在各断点保持统一节奏，避免局部过密或过疏；设置页区块间距统一为 12px（手机 10px），区块头与内容区按 16/14/12px 逐级收紧；手机端顶层列表卡片与页面内容等宽、间距 8px、圆角 12px，嵌入卡片或弹窗内的移动列表使用无边框分隔行，不再嵌套独立卡片。
- **输入框文字**：可编辑单行输入框自身不得设置 `overflow: hidden; text-overflow: ellipsis`（省略号仅用于占位符），长值未聚焦时应从开头显示并在失焦后将 `scrollLeft` 归零，避免移动端保留滚动位置而展示中段文字。
- **滚动链透传**：除主滚动容器 `.st-main` 外，内层滚动区（`.st-scroll-area`、弹窗内容区、弹窗移动列表、公开页下拉列表等）不使用 `overscroll-behavior: contain`，内层滚到边界后继续滚轮或触摸滑动应带动外层主内容区或页面滚动。
- **对齐**：表格列、卡片标题与操作区、筛选项、表单标签与输入、分页底栏保持统一基线和对齐方式；同一类卡片在不同页面保持一致的头部结构与操作位置。
- **功能分布**：高频筛选与主要操作靠近数据主体，次要操作收拢但可发现；设置、状态、详情与危险操作分区清晰，移动端优先保证主任务可达。

每次涉及界面的迭代都应在桌面（≥1024px）、平板（640–1023px）、手机（≤639px）以及短视口下检查实际渲染、控制台输出与关键交互，覆盖亮/暗主题及受影响弹窗，并把未验证项写入回复。

## GitHub Actions 工作流硬性规则

### 1. 触发分支范围

- 普通工作流的自动触发（`push`、`pull_request`）只允许面向 `main` 和 `dev`；`push` 使用 `branches: [main, dev]` 形式限制，`pull_request` 限制的是目标分支。
- **全局手动触发规则：** 工作流通常必须配置 `workflow_dispatch`；`quality-checks.yml`、`main-inclusion.yml`、`sync-main-to-dev.yml` 是明确例外，不配置手动触发。
- **工作流专属触发规则：** `quality-checks.yml` 仅在 `dev` push 以及目标分支为 `main` / `dev` 的 PR 时触发；`main-inclusion.yml` 仅在目标分支为 `main` / `dev` 的 PR 时触发；`sync-main-to-dev.yml` 仅在目标为 `main` 的 PR 合并后自动同步，不配置手动触发。不得使用 `tags` 自动触发发布。
- `workflow_dispatch` 即使保留为手动入口，也必须通过 job 级 `if` 或等效校验限制实际执行范围。发布工作流的所有 job 都必须显式校验 `github.ref == 'refs/heads/main'`。
- `.github/workflows/cleanup-obsolete-workflow-runs.yml` 是唯一分支限制例外：只允许 `schedule` 与 `workflow_dispatch`，不对分支设置限制，不增加 `push` / `pull_request`。

### 2. 发布权限

- 所有会发布、推送或覆盖正式发布产物的流程（包括 Docker 镜像发布）只允许在 `main` 上实际执行。
- 发布工作流的每个 job 都要有明确的 `main` 分支保护条件，不能只依赖触发器限制。
- 自动发布触发条件必须显式限制在 `main`；手动入口从非 `main` 引用触发时不得执行发布阶段。

### 3. 并发规则

每个工作流都必须在工作流顶层配置以下并发策略，不能简化组名或省略字段：

```yaml
concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
  cancel-in-progress: true
```

这保证同一工作流、同一 ref 只保留最新运行；不同工作流或不同 ref 互不取消。

### 4. 修改工作流前后的检查清单

每次新增或修改 `.github/workflows/*.yml` / `*.yaml` 时，必须：

1. 先阅读本文件和 `docs/operations.md`，并读取 `dev` 上最新的相关工作流。
2. 确认每个工作流都配置 `workflow_dispatch`（上述三个明确例外除外），并核对触发器、目标分支限制、手动触发的 job 级保护以及发布权限符合上述规则。
3. 确认工作流顶层存在正确的 `concurrency` 配置。
4. 运行 `bun run check:workflows`（工作流离线校验）并执行 YAML 解析核对；若未实际运行验证，必须明确说明。
5. 如工作流行为或维护方式变化，同步更新 `docs/operations.md` 及其他相关文档。

## 发布与版本规则

- 镜像为 `ghcr.io/geekmus/subgate`，只构建 `linux/arm64`；不再接受 `v*` 标签自动发布或从非 `main` 分支发布。
- 发布版本由 `.github/workflows/publish-image.yml` 自动计算，格式为 `YYYY.MM.DD` 或 `YYYY.MM.DD.N`：以 `Asia/Shanghai` 当天日期为基础，同一天已有发布时自动递增 `N`；镜像发布版本不再从 `package.json` 读取（`package.json` 不再声明 `version`）。
- 自动发布工作流监听 `main` 上会进入镜像的构建输入（`server/**`、`src/**`、`Dockerfile`、构建配置等），合并到 `main` 即自动检查、测试并发布；`workflow_dispatch` 仅允许在 `main` 上执行。发布前读取 GHCR 版本标签列表（`tags/list`）并取最新日期版本，拒绝发布早于当前发布日或会回退的版本；仅有旧格式标签（如 `main`、`latest`）时自动迁移为当天日期版本。
- 发布工作流通过 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 构建参数注入版本号、提交号与分支；本地构建时 `build.rs` 按 `APP_VERSION` → 根目录 `VERSION` 文件 → 精确匹配的日期 git tag → 当天 `+dev` 解析版本，提交号/分支优先取 `APP_COMMIT` / `APP_BRANCH`，其次取 git，缺失时为 `unknown`（发布镜像不得显示 `dev`）。
- 不要绕过发布工作流的日期与 GHCR 版本标签校验直接手动推送镜像；修改发布相关配置后同步更新 README、docs/GUIDE.md 与 docs/operations.md。
