# 运维与发布

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时生效；首次登录后请立即修改）。

## 1. 镜像与版本

- **镜像**：`ghcr.io/geekmus/subgate`（标签 `latest` 与日期版本 `YYYY.MM.DD` / `YYYY.MM.DD.N`，按 `Asia/Shanghai` 计算，`package.json` 不声明 `version`）。
- **四架构清单**：`linux/amd64`、`linux/arm64`（原生 Runner）与 `linux/386`、`linux/arm/v7`（`Dockerfile.cross` 交叉编译 musl），不使用 QEMU。
- **版本注入**：构建参数 `APP_VERSION` / `APP_COMMIT` / `APP_BRANCH` 写入 `/version`、后台版本弹窗与 OCI annotations。本地构建按 `APP_VERSION` → `VERSION` 文件 → 日期 git tag → 当天 `+dev` 解析。

## 2. 发布流程

- **自动发布**（`.github/workflows/publish-image.yml`）：仅监听 `main` 上影响镜像的文件变更（代码、配置、`Cargo.*`、`package.json`、`Dockerfile` 等；纯文档或工作流修改不触发）。流程：计算日期版本并校验不回退 → 运行 `bun run check` 与 `bun run test` → 四平台并行构建并按 digest 推送 → `imagetools` 合成多架构清单。
- **手动发布**：在 Actions 页面从 `main` 手动触发 `publish-image.yml`（非 `main` 分支不执行任何 job，同样校验版本号不回退）。
- **PR 构建校验**（`build-image.yml`）：PR 阶段按同样四平台矩阵只构建不推送。

## 3. 容器更新

更新前建议备份 `/data`（含 `subgate.db` 与 `db.key`）：

```bash
docker compose pull && docker compose up -d
```

`docker run` 部署请拉取最新镜像后，按原端口映射、`/data` 挂载、`docker.sock` 与环境变量重建容器。

## 4. 托管转换器运维

- **镜像白名单**：仅支持托管 `asdlokj1qpi23/subconverter`（允许自定义标签与镜像加速前缀），其他来源拒绝安装。
- **蓝绿更新与回滚**：重命名旧容器 → 建新容器 → 健康检查 → 切换托管后端并清缓存 → 删除旧容器；任一步失败自动恢复旧容器；成功后保留上一镜像 ID 支持一键回滚。
- **自动更新**：按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 定时检查，也可在页面或 `POST /api/admin/converters/auto-update/run` 手动触发。
- **托管后端**：`source=managed` 由实例接管，后端池禁止直接改地址/Token 或删除；卸载请在「托管转换器」页操作（不删除镜像），异常未绑定可调用 `POST /api/admin/converters/{id}/bind-backend`。

## 5. 分支与 GitHub Actions 规则

- 长期分支仅保留 `main`（受保护发布分支，仅 PR 合入）与 `dev`（开发主线）。合并 `main` 后由 `sync-main-to-dev.yml` 自动同步回 `dev`；PR 需通过 `main-inclusion.yml` 与 `quality-checks.yml`。
- 仓库工作流清单：`quality-checks.yml`、`build-image.yml`、`main-inclusion.yml`、`sync-main-to-dev.yml`、`publish-image.yml`、`cleanup-obsolete-workflow-runs.yml`。
- **修改工作流必读 [AGENTS.md](../AGENTS.md)**：
  1. 除 `quality-checks.yml`、`main-inclusion.yml`、`sync-main-to-dev.yml` 外，须配置 `workflow_dispatch`；禁止 `tags` 自动触发。
  2. 正式发布 job 必须具备 `main` 分支保护；`cleanup-obsolete-workflow-runs.yml` 仅限 `schedule` 与 `workflow_dispatch`。
  3. 顶层必须配置并发隔离：`group: ${{ github.workflow }}-${{ github.ref }}`、`cancel-in-progress: true`。
  4. 修改后执行 `bun run check:workflows` 验证。
