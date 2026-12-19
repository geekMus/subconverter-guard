# 运维与发布

## Docker 镜像与版本

- 镜像：`ghcr.io/geekmus/subconverter-guard`
- 默认标签：`latest`
- 架构：仅 `linux/arm64`
- 版本来源：由发布工作流自动计算，格式 `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`（例如 `2026.12.19`、`2026.12.19.1`），无需手动维护版本号（`package.json` 不再声明 `version`）。
- 自动发布：合并到 `main` 且改动涉及会进入镜像的构建输入（`server/**`、`src/**`、`index.html`、`package.json`、`bun.lock`、`Cargo.toml`、`Cargo.lock`、`build.rs`、`Dockerfile`、`vite.config.ts`、`tsconfig*.json` 与发布工作流自身）时触发；也可在 GitHub Actions 页面选择 `main` 手动运行 `publish-image.yml`（非 `main` 引用不会执行任何 job）。
- 发布时区：`Asia/Shanghai`。以当天日期作为基础版本；同一天已有发布时自动递增修订号（`.1`、`.2`…）。
- 发布前检查：
  1. 计算 `Asia/Shanghai` 当天日期版本；
  2. 通过 GHCR 版本标签列表（`tags/list`）读取最新日期版本；
  3. 同一天已有版本时自动递增修订号；拒绝发布早于当前发布日的版本；仅有旧格式标签（如 `main`、`latest`）时自动迁移到当天版本；
  4. 运行 `bun run check` 与 `bun run test`，全部通过后才构建镜像。
- 发布结果：推送镜像标签 `ghcr.io/geekmus/subconverter-guard:<version>` 与 `latest`，通过构建参数 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 注入镜像内的 `/version` 与后台版本信息，并写入 OCI labels 与 manifest annotations。
- 旧版本清理：发布成功后会通过 GitHub Packages API 删除除本次版本外的全部历史镜像版本（包括旧日期标签与未标记版本），使 GHCR 只保留最新活动版本；依赖工作流的 `packages: write` 权限，清理失败会使发布任务失败并提示检查清理日志。

### 发布新版本

1. 在 `dev` 完成改动并通过 Pull Request 合入 `main`；无需提前维护版本号，合并后由发布工作流自动计算当天日期版本（同一天多次合入自动递增 `.1`、`.2`…）。
2. 仅文档、规则或不被镜像包含的变更合并到 `main` 不会触发构建；需要重新发布时可在 Actions 页面选择 `main` 手动运行 `publish-image.yml`。
3. 如工作流执行失败，修复后重新合入或在 Actions 页面选择 `main` 手动运行即可；发布前会再次与 GHCR 已有版本标签比较，不会回退或覆盖更高版本。
4. 发布前请在 `main` 保留必需检查通过的状态；首次发布后如 GHCR 包为私有，请在 Packages 设置中确认可见性。

具体发布工作流见 [.github/workflows/publish-image.yml](../.github/workflows/publish-image.yml)。

## 更新已部署容器

使用仓库的 Compose 配置时（`ADMIN_PASSWORD` 可留空；未设置时首次启动会生成随机密码并输出到日志）：

```bash
cp .env.example .env
# ADMIN_PASSWORD 可留空；按需修改 UPSTREAM_* 等配置
docker compose pull
# 默认不发布宿主机端口：
docker compose up -d
# 需要直接映射端口时显式叠加端口层：
docker compose -f docker-compose.yml -f docker-compose.ports.yml up -d
docker compose logs subconverter-guard 2>&1 | grep "generated random admin password"
```

直接使用 `docker run`（注意保留原有数据目录、端口和额外环境变量；**必须使用宿主机路径映射到 `/data`，不要使用命名卷**）：

```bash
docker pull ghcr.io/geekmus/subconverter-guard:latest
docker stop subconverter-guard
docker rm subconverter-guard
docker run -d \
  --name subconverter-guard \
  --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -e UPSTREAM_URL=http://<subconverter-host>:25500 \
  -v /opt/subconverter-guard/data:/data \
  ghcr.io/geekmus/subconverter-guard:latest
```

不要为了升级而删除持久化数据；升级前建议先通过后台备份或复制路径映射目录中的数据库。未设置 `ADMIN_PASSWORD` 时，首次启动日志会输出 `generated random admin password`；登录后可在「设置 → 管理密码」修改，修改后的密码以加盐哈希保存在数据库。管理后台默认仅建议监听本机回环 `127.0.0.1:27101`，远程管理优先使用 SSH 端口转发；更完整的环境变量与行为说明见 [GUIDE.md](GUIDE.md)。

## GitHub 仓库维护

### 分支与合并策略

- 长期保留分支只有 `main` 与 `dev`。所有代码、文档、配置与工作流改动都在 `dev` 进行，`main` 只通过 Pull Request 合入。
- 合并到 `main` 的 PR 会由 `sync-main-to-dev.yml` 自动把最新 `main` 合并回 `dev`；所有面向 `main` / `dev` 的 PR 都会运行 `main-inclusion.yml`，要求当前分支包含最新 `main`（兼容 Squash Merge）。
- 已在 GitHub 仓库设置中启用与 Simple Theme 对齐的 5 条分支 Rulesets（均为 active，属于仓库设置而非仓库文件）：
  1. **强制PR合入**：仅默认分支 `main`；要求通过 Pull Request 合入，允许 merge / squash / rebase，要求解决所有 review 线程并忽略过期审批；不要求固定审批人数。
  2. **更新分支启用状态检查**：仅默认分支 `main`；要求必需检查 `主分支包含性检查` 与 `质量检查门槛` 均通过，且分支必须与最新 `main` 同步（strict）。
  3. **禁止主分支更新**：仅默认分支 `main`；禁止直接更新，维护者 `geekMus` 仅可通过 PR 合入（bypass_mode: pull_request）。
  4. **禁止删除分支**：覆盖默认分支 `main`、`dev` 与 `releases/**/*`。
  5. **禁止强制推送**：覆盖全部分支。
- 规则生效后 `main` 与 `dev` 均为受保护分支；如需查看或调整，请在 GitHub 仓库 Settings → Rules → Rulesets 页面操作。

### 工作流清单

- [代码质量检查](../.github/workflows/quality-checks.yml)：仅在 `dev` 分支 push，以及目标分支为 `main` / `dev` 的 Pull Request 时启动；不配置手动触发。代码正确性检查（`bun run check`）与 Rust 单元测试并行执行（使用 Rust 构建缓存），由 `质量检查门槛` 汇总作为合并门禁。
- [主分支包含性检查](../.github/workflows/main-inclusion.yml)：仅在目标分支为 `main` / `dev` 的 Pull Request 时启动；不响应 push，也不配置手动触发。单个任务完成检出、获取 `main` 与包含性检查，兼容 Squash Merge。
- [合并后同步 main 到 dev](../.github/workflows/sync-main-to-dev.yml)：仅在目标为 `main` 的 PR 确实合并后，自动将最新 `main` 合并到 `dev`；不配置手动触发。若存在冲突会停止并提示人工处理。
- [构建并发布 Docker 镜像](../.github/workflows/publish-image.yml)：在 `main` 上按 `Asia/Shanghai` 当天日期自动计算版本并与 GHCR 版本标签比较，运行检查与测试后发布 `linux/arm64` 镜像。镜像构建使用 GitHub 原生 `ubuntu-24.04-arm` Runner（不再经过 QEMU 模拟），并通过 Rust 缓存与 Docker 依赖层缓存缩短构建时间。
- [清理废弃工作流记录](../.github/workflows/cleanup-obsolete-workflow-runs.yml)：只允许定时与手动触发，不设置分支限制；清理已从默认分支移除的工作流历史运行记录。
- [Agent 项目级强制规则](../AGENTS.md)：分支操作、工作流触发限制、发布权限与并发策略，新增或修改工作流前必须阅读。
- [贡献指南](../CONTRIBUTING.md) 与 [安全政策](../SECURITY.md)：提交规范、验证要求与漏洞报告方式。
- [Release 分类配置](../.github/release.yml)：为 GitHub Release 自动生成分类说明。

### 工作流强制规则

新增或修改任何 GitHub Actions 工作流前，必须先阅读仓库根目录的 [AGENTS.md](../AGENTS.md)，并遵守以下不可自行放宽的规则：

1. **手动触发：** 工作流通常必须配置 `workflow_dispatch`；`quality-checks.yml`、`main-inclusion.yml` 与 `sync-main-to-dev.yml` 是明确例外，不配置手动触发。
2. **分支范围：** `quality-checks.yml` 仅在 `dev` push 以及目标分支为 `main` / `dev` 的 PR 时触发；`main-inclusion.yml` 仅在目标分支为 `main` / `dev` 的 PR 时触发；`sync-main-to-dev.yml` 仅在目标为 `main` 的 PR 已合并时自动同步。不得使用 `tags` 自动触发。
3. **发布限制：** 所有正式发布动作只允许在 `main` 执行，发布工作流每个 job 都要有明确的 `main` 分支保护条件。
4. **唯一例外：** 清理废弃工作流记录只允许 `schedule` 和 `workflow_dispatch` 触发，不设置分支限制。
5. **并发隔离：** 每个工作流必须在工作流顶层使用以下配置，不能改成固定组名或省略任一字段：

   ```yaml
   concurrency:
     group: ${{ github.workflow }}-${{ github.ref }}
     cancel-in-progress: true
   ```

   这保证同一工作流、同一 ref 只保留最新运行；不同工作流或不同 ref 互不取消。
6. **验证与同步：** 修改后运行 `bun run check:workflows` 检查工作流规则与 action 版本，核对 `workflow_dispatch`、触发器、Job 条件与并发配置，并同步更新相关文档。未实际运行验证时必须如实说明。

工作流行为以仓库中的 YAML 文件为准；若本页与 [AGENTS.md](../AGENTS.md) 的强制规则有不一致，以 `AGENTS.md` 为准，并应及时修正文档。
