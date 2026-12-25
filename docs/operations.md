# 运维与发布

镜像发布、日期版本、容器更新、转换器运维与仓库工作流。首次部署见 [DEPLOY.md](DEPLOY.md)，功能与配置见 [GUIDE.md](GUIDE.md)。

## 1. 镜像与版本

- **镜像**：`ghcr.io/geekmus/subgate`，默认标签 `latest`。
- **架构**：`linux/amd64`（x86_64 服务器 / NAS）、`linux/arm64`、`linux/386`（32 位 x86）、`linux/arm/v7` 的多架构清单。amd64 / arm64 使用对应架构的原生 Runner；386 / armv7 用 `Dockerfile.cross` 在原生 amd64 上交叉编译为 musl 静态二进制；全部不使用 QEMU。其他架构请通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 反馈。
- **版本**：由发布工作流按 `Asia/Shanghai` 当天日期计算，格式 `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`。`package.json` 不声明 `version`，无需手动维护。
- **注入**：通过 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 构建参数注入 `/version` 与后台版本信息，并写入 OCI labels 与 manifest annotations。本地构建按 `APP_VERSION` → 根目录 `VERSION` → 精确匹配的日期 git tag → 当天 `+dev` 解析；提交号 / 分支优先取 `APP_COMMIT` / `APP_BRANCH`，缺失为 `unknown`。

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即修改）。

## 2. 发布流程

### 自动发布

监听 `main` 上会进入镜像的输入：`server/**`、`src/**`、`index.html`、`package.json`、`bun.lock`、`Cargo.toml`、`Cargo.lock`、`build.rs`、`Dockerfile`、`vite.config.ts`、`vite.public.config.ts`、`tsconfig*.json`。仅文档、规则、Compose 或工作流本身变更不会触发。

流程：

1. 按当天日期计算版本，读取 GHCR `tags/list`；同日已有版本则递增修订号，拒绝早于当前发布日或会回退的版本。仅有旧格式标签（`main`、`latest` 等）时自动迁移为当天版本。
2. 运行 `bun run check` 与 `bun run test`。
3. `publish` 作业按平台矩阵并行构建并按 digest 推送：amd64 走 `ubuntu-24.04`、arm64 走 `ubuntu-24.04-arm`；386 / armv7 在 `ubuntu-24.04` 上用 `Dockerfile.cross`（`messense/rust-musl-cross` 工具链）交叉编译。
4. `merge` 作业用 `docker buildx imagetools` 合成多架构清单，并校验 `latest` 与版本标签都包含四个平台。
5. 镜像嵌入 `dist/web` 与 `dist/public`，同时写入 OCI labels 与 manifest annotations。

PR 阶段由 `build-image.yml` 以相同四平台矩阵只构建不推送，合并前即可发现平台问题。

### 手动发布

在 Actions 页面选择 `publish-image.yml` 并从 `main` 手动运行；非 `main` 引用不会执行任何 job。手动运行同样走日期版本与 GHCR 标签校验，不允许绕过校验直接推送镜像。

### 发布检查清单

- `main` 必需检查通过，PR 包含最新 `main`。
- 版本标签高于 GHCR 已有日期版本；没有回退风险。
- 发布后确认 `latest` 与版本标签均包含四个平台。
- 首次发布后如 GHCR 包为私有，确认 Packages 可见性为 Public。
- 失败时修复后重新合入或从 `main` 重跑；不要手动覆盖 GHCR 标签。

工作流见 [.github/workflows/publish-image.yml](../.github/workflows/publish-image.yml)。

## 3. 更新已部署容器

Compose 部署：

```bash
docker compose pull
docker compose up -d
```

`docker-compose.yml` 默认发布转换入口 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}` 与仅宿主机回环的管理后台 `127.0.0.1:${ADMIN_PORT:-27101}`，以读写权限挂载 `/var/run/docker.sock`。首次启动后端列表为空，请登录后台添加外部后端或安装托管转换器。

直接使用 `docker run` 时保留原有端口映射、`/data` 挂载、Docker socket 与额外环境变量，重新运行新镜像：

```bash
docker pull ghcr.io/geekmus/subgate:latest
docker stop subgate
docker rm subgate
docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest
```

升级前建议复制数据目录中的数据库文件。管理员密码保存在数据库并优先于 `ADMIN_PASSWORD`；管理后台仅建议监听回环或通过 SSH 端口转发访问。完整部署与安全边界见 [DEPLOY.md](DEPLOY.md) 与 [GUIDE.md](GUIDE.md)。

## 4. 托管转换器运维

- **Docker 方式**：仅支持托管 `subconverter`，内置社区增强版 `asdlokj1qpi23/subconverter:latest`（v0.9.9 系列，支持 Sing-box / Clash Meta 与 anytls、mieru、hysteria2、tuic 等），允许自定义标签与 `docker.1ms.run/` 等镜像前缀，其他来源的新安装会被拒绝。
- **蓝绿更新**：重命名旧容器 → 创建新容器 → 健康检查 → 切换托管后端与清缓存 → 删除旧容器；任一步失败会清理新容器、恢复旧容器原名并保留旧实例。成功后保留上一版本镜像 ID，可一键回滚。
- **自动更新**：后台任务按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 扫描到期实例，也可在页面或调用 `POST /api/admin/converters/auto-update/run` 触发。镜像更新检查优先调用 Docker Engine `/distribution/{image}/json`，失败回退匿名 v2 接口（支持 Docker Hub 与常见 Bearer 鉴权）。
- **托管后端**：托管后端（`source=managed`）由实例管理，后端池页禁止修改地址 / Token 与直接删除；需在「托管转换器」页卸载实例（不删除已拉取镜像）。编辑托管后端仅提交权重、启停、超时与标签。异常未登记时可通过 `POST /api/admin/converters/{id}/bind-backend` 重新绑定。
- **遗留兼容与备份**：升级前遗留的进程模式实例会在启动时标记不可用并禁用对应托管后端，可在「托管转换器」页卸载后改用 Docker 重新安装。实例配置保存在 `converter_instances` 表，备份 / 迁移保留数据库即可。

## 5. GitHub 仓库维护

### 分支与合并

- 长期保留分支只有 `main` 与 `dev`。所有代码、文档、配置与工作流改动都在 `dev` 进行，`main` 只通过 Pull Request 合入。
- 合入 `main` 的 PR 由 `sync-main-to-dev.yml` 自动将最新 `main` 合并回 `dev`；面向 `main` / `dev` 的 PR 运行 `main-inclusion.yml`，要求当前分支包含最新 `main`（兼容 Squash Merge）。
- 仓库启用 5 条 active 分支 Rulesets：
  1. **强制 PR 合入**：仅 `main`；要求通过 Pull Request 合并，允许 merge / squash / rebase，要求解决所有 review 线程并忽略过期审批，不要求固定审批人数。
  2. **更新分支状态检查**：仅 `main`；要求必需检查 `主分支包含性检查` 与 `质量检查门槛` 通过，且分支与最新 `main` 同步（strict）。
  3. **禁止主分支更新**：仅 `main`；禁止直接更新，维护者 `geekMus` 仅可通过 PR 合入（`bypass_mode: pull_request`）。
  4. **禁止删除分支**：覆盖 `main`、`dev` 与 `releases/**/*`。
  5. **禁止强制推送**：覆盖全部分支。

### 工作流

- [代码质量检查](../.github/workflows/quality-checks.yml)：仅在 `dev` push 及目标为 `main` / `dev` 的 PR 时触发，不配置手动触发；`bun run check` 与 Rust 静态检查 / 单元测试并行执行，由 `质量检查门槛` 汇总作为合并门禁。
- [多架构构建校验](../.github/workflows/build-image.yml)：面向 `main` / `dev` 的 PR 且涉及镜像输入时触发，以四平台矩阵只构建不推送；支持手动触发。
- [主分支包含性检查](../.github/workflows/main-inclusion.yml)：仅在目标为 `main` / `dev` 的 PR 时触发，不响应 push 且不配置手动触发。
- [合并后同步 main 到 dev](../.github/workflows/sync-main-to-dev.yml)：仅在目标为 `main` 的 PR 合并后自动同步，不配置手动触发；冲突时停止并提示人工处理。
- [构建并发布 Docker 镜像](../.github/workflows/publish-image.yml)：仅在 `main` 上按 `Asia/Shanghai` 日期版本发布；手动入口同样受 `github.ref == refs/heads/main` 的 job 级保护。
- [清理废弃工作流记录](../.github/workflows/cleanup-obsolete-workflow-runs.yml)：仅允许 `schedule` 与 `workflow_dispatch`，不设置分支限制。

### 工作流硬规则

新增或修改 GitHub Actions 前必须先读 [AGENTS.md](../AGENTS.md)，并遵守：

1. **手动触发**：通常必须配置 `workflow_dispatch`；`quality-checks.yml`、`main-inclusion.yml`、`sync-main-to-dev.yml` 是明确例外，不配置手动触发。
2. **分支范围**：`quality-checks.yml` 仅 `dev` push 与目标为 `main` / `dev` 的 PR；`main-inclusion.yml` 仅目标为 `main` / `dev` 的 PR；`sync-main-to-dev.yml` 仅目标为 `main` 的 PR 合并后自动同步。不得使用 `tags` 自动触发。
3. **发布限制**：所有正式发布动作只允许在 `main` 执行，发布工作流每个 job 必须有明确的 `main` 分支保护条件。
4. **唯一例外**：清理废弃工作流记录只允许 `schedule` 和 `workflow_dispatch`，不设置分支限制。
5. **并发隔离**：每个工作流顶层必须配置：

   ```yaml
   concurrency:
     group: ${{ github.workflow }}-${{ github.ref }}
     cancel-in-progress: true
   ```

   同一工作流、同一 ref 只保留最新运行；不同工作流或不同 ref 互不取消。
6. **验证与同步**：修改后运行 `bun run check:workflows` 核对触发器、job 条件、action 版本与并发配置，并同步更新相关文档。

工作流行为以仓库 YAML 为准；若本页与 [AGENTS.md](../AGENTS.md) 的强制规则不一致，以 `AGENTS.md` 为准并及时修正文档。
