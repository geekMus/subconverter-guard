# 运维与发布

> 镜像发布、日期版本规则、容器更新、转换器托管运维及仓库工作流规范。首次部署见 [DEPLOY.md](DEPLOY.md)，功能与配置见 [GUIDE.md](GUIDE.md)。

---

## 1. Docker 镜像与版本

- 镜像：`ghcr.io/geekmus/subgate`；默认标签 `latest`；架构为 `linux/amd64`（x86_64 服务器 / NAS）、`linux/arm64`、`linux/386`（32 位 x86）、`linux/arm/v7` 的多架构清单。amd64 / arm64 使用对应架构的原生 Runner，386 / armv7 用 `Dockerfile.cross` 在原生 amd64 上交叉编译为 musl 静态二进制，全部不使用 QEMU。如需 `linux/arm/v6` 等其他架构，欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 反馈。
- 版本由发布工作流自动计算，格式 `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`（例如 `2026.12.19`、`2026.12.19.1`），时区为 `Asia/Shanghai`，无需手动维护版本号（`package.json` 不声明 `version`）。
- 自动发布：合并到 `main` 且改动涉及进入镜像的输入（`server/**`、`src/**`、`index.html`、`package.json`、`bun.lock`、`Cargo.toml`、`Cargo.lock`、`build.rs`、`Dockerfile`、`vite.config.ts`、`vite.public.config.ts`、`tsconfig*.json`）时触发；仅文档、规则、Compose 配置或工作流本身变更不会触发。也可在 Actions 页面从 `main` 手动运行 `publish-image.yml`（非 `main` 引用不会执行任何 job）。
- 发布前校验：按当天日期计算版本 → 读取 GHCR `tags/list` → 同日已有版本则递增修订号，拒绝早于当前发布日的版本；仅有旧格式标签（`main`、`latest` 等）时自动迁移为当天版本 → 运行 `bun run check` 与 `bun run test` → 构建并推送 `<version>` 与 `latest` 标签。
- 发布结果：通过构建参数 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 注入 `/version` 与后台版本信息，并写入 OCI labels 与 manifest annotations；镜像同时嵌入管理台 `dist/web` 与公开页 `dist/public`；`publish` 作业按平台矩阵并行构建并按 digest 推送：amd64 走 `ubuntu-24.04`、arm64 走 `ubuntu-24.04-arm`，386 与 armv7 在 `ubuntu-24.04` 上用 `Dockerfile.cross`（`messense/rust-musl-cross` 工具链）交叉编译；`merge` 作业用 `docker buildx imagetools` 合成多架构清单，并校验 `latest` 与版本标签都包含这四个平台。PR 阶段由 `build-image.yml` 以相同矩阵只构建不推送，提前发现平台构建问题。

### 发布新版本

1. 在 `dev` 完成改动并通过 Pull Request 合入 `main`；无需提前维护版本号，合并后自动计算并发布当天日期版本（同日多次合入自动递增）。
2. 仅文档、规则、Compose 或工作流本身的变更不会触发构建；如需重新发布，可在 Actions 页面选择 `main` 手动运行 `publish-image.yml`。
3. 工作流失败时修复后重新合入或手动重跑；发布前会再次比较 GHCR 版本标签，不会回退或覆盖更高版本。
4. 发布前请保持 `main` 必需检查通过；首次发布后如 GHCR 包为私有，请确认 Packages 可见性为 Public。

工作流见 [.github/workflows/publish-image.yml](../.github/workflows/publish-image.yml)。

---

## 2. 更新已部署容器

使用仓库 Compose 配置时（`ADMIN_PASSWORD` 可留空；未设置时默认管理密码为 `password`，首次登录后请立即修改）：

```bash
# 可选：cp .env.example .env 后按需修改端口、时区等
docker compose up -d
```

`docker-compose.yml` 默认发布转换入口（`${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}`）与仅宿主机回环的管理后台（`127.0.0.1:${ADMIN_PORT:-27101}`），以读写（rw）权限挂载 `/var/run/docker.sock` 使转换器托管开箱即用（自动检测并连接，自动识别容器网络）。首次启动后端列表为空，请登录后台在「后端池」页添加外部后端，或在「托管转换器」页安装托管转换器。

直接使用 `docker run` 时，保留原有端口映射、`/data` 宿主机路径挂载、Docker socket 读写挂载与额外环境变量重新运行新镜像：

```bash
docker pull ghcr.io/geekmus/subgate:latest
docker stop subgate
docker rm subgate
docker run -d \
  --name subgate \
  --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest
```

不要为升级删除持久化数据；升级前建议复制数据目录中的数据库文件。修改后的管理员密码保存在数据库并优先于 `ADMIN_PASSWORD` 与默认密码；后台默认仅建议监听回环或用 SSH 端口转发访问。完整部署、默认值与安全边界见 [DEPLOY.md](DEPLOY.md) 与 [GUIDE.md](GUIDE.md)。

---

## 3. 内置转换器托管运维

- **Docker 方式**：后台「托管转换器」页仅支持托管 `subconverter`，内置社区增强版 `asdlokj1qpi23/subconverter:latest` 镜像（v0.9.9 系列，支持 Sing-box / Clash Meta 与 anytls、mieru、hysteria2、tuic 等新协议；允许自定义标签与 `docker.1ms.run/` 等镜像前缀，其他仓库包括官方 `tindy2013/subconverter` 会被拒绝新安装）。基础 `docker-compose.yml` 以读写（rw）权限挂载 `/var/run/docker.sock`，启动后自动检测连接并识别容器网络，无需设置 `DOCKER_API_URL` 或填写连接地址。Docker 挂载只有 rw / ro，没有只写，只读不能限制 Docker API 写入；`ro` 不是降权方案。
- **受限代理加固**：需要降低权限时使用 `docker-socket-proxy` 加固层（Compose v2.24+）：

  ```bash
  docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
  ```

  加固层以 `!override` 移除 subgate 的 socket 挂载，并注入 `DOCKER_API_URL=http://docker-socket-proxy:2375`、`DOCKER_NETWORK`、`CONVERTER_AUTO_UPDATE_CHECK_SEC`；代理只读挂载宿主机 socket，仅在内网暴露 `2375`，允许的写操作由 API 白名单控制（已放行 `CONTAINERS` / `IMAGES` / `NETWORKS` / `DISTRIBUTION` / `POST`、容器启动 / 停止 / 重启及 `VERSION` / `PING`）。不要将 Docker API 或代理端口发布到宿主机 / 公网；代理模式无需额外放行 `EXEC`、`VOLUMES`、`SYSTEM`。
- **连接优先级**：已挂载本机 socket > 后台 / API 保存的手动地址 > `DOCKER_API_URL` > `DOCKER_HOST`；`DOCKER_API_URL` / `DOCKER_HOST` 支持 `unix://`、`npipe://`、`tcp://`、`http(s)://`。`GET /api/admin/converters/settings` 仍返回连接地址、来源（`dockerApiUrlSource`）与自动检测结果（`detectedDockerApiUrl`），兼容 API 保留 `PUT /api/admin/converters/settings` 与连通性测试（优先级低于已挂载本机 socket）。未配置或检测失败时，「托管转换器」页只显示连接引导与重新检测，不显示实例列表。
- **实例命名**：实例名称由用户自定义并原样用作 Docker 容器名、网络别名与托管后端名（例如 `abc`，不拼接前缀、ID 或随机后缀）。更新、回滚或重配时先把旧容器临时重命名为 `<名称>-previous-<后缀>` 释放名称，失败时恢复原容器与原名；宿主机已有同名容器时返回名称冲突提示；启动时会迁移旧 `转换器:` 后端名与旧容器名。
- **容器配置**：每个实例可配置挂载网络（留空自动识别；不支持 `host` / `none`）、bind / 命名卷挂载（只读 / 读写，最多 16 条）、端口声明与映射（最多 32 条，支持 IPv4/IPv6 宿主机 IP、tcp/udp；仅填写容器端口时不映射宿主机端口、不随机分配）、DNS（最多 8 个）、额外 Hosts（最多 16 条）、环境变量（最多 32 个）与重启策略（`no` / `on-failure` / `always` / `unless-stopped`，留空按 Docker 默认 `no`）。不提供 privileged、capabilities、device/GPU、host PID 或自定义 Docker socket 等特权选项；配置保存在 `converter_instances.docker_config_json`，运行中修改会重建容器，停止状态修改会在下次启动时重建。带固定宿主机端口或固定 IP 时重建会短暂中断并自动恢复旧容器。
- **更新与回滚**：Docker 更新采用蓝绿流程（旧容器临时重命名 → 创建同名新容器 → 健康检查 → 切换托管后端与清缓存 → 删除旧容器），任一步失败清理新容器、恢复旧容器原名并保留旧实例；成功后保留上一版本镜像 ID 可一键回滚。自动更新由后台任务按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 扫描到期实例，亦可在页面或调用 `POST /api/admin/converters/auto-update/run` 触发。镜像更新检查优先调用 Docker Engine `/distribution/{image}/json`，失败回退匿名 v2 接口（支持 Docker Hub 与常见 Bearer 鉴权）。
- **托管后端**：托管后端（`source=managed`）由实例管理，后端池页禁止修改地址 / Token 与直接删除，需在「托管转换器」页卸载实例（卸载不删除已拉取镜像）；编辑托管后端仅提交权重、启停、超时与标签。后端池页「添加后端」默认提供「关联已部署转换器」，自动复用实例地址与 Token；异常未登记时可通过 `POST /api/admin/converters/{id}/bind-backend` 重新绑定。
- **遗留兼容与备份**：升级前遗留的进程模式实例会在启动时标记不可用并禁用对应托管后端，可在「托管转换器」页卸载后改用 Docker 重新安装；自动更新与生命周期仅支持 Docker。实例配置保存在 SQLite 的 `converter_instances` 表，备份 / 迁移保留数据库即可。

---

## 4. GitHub 仓库维护

### 分支与合并策略

- 长期保留分支只有 `main` 与 `dev`。所有代码、文档、配置与工作流改动都在 `dev` 进行，`main` 只通过 Pull Request 合入。
- 合并到 `main` 的 PR 由 `sync-main-to-dev.yml` 自动将最新 `main` 合并回 `dev`；所有面向 `main` / `dev` 的 PR 运行 `main-inclusion.yml`，要求当前分支包含最新 `main`（兼容 Squash Merge）。
- GitHub 仓库已启用 5 条 active 分支 Rulesets（属于仓库设置而非仓库文件）：
  1. **强制 PR 合入**：仅 `main`；要求通过 Pull Request 合并，允许 merge / squash / rebase，要求解决所有 review 线程并忽略过期审批，不要求固定审批人数。
  2. **更新分支状态检查**：仅 `main`；要求必需检查 `主分支包含性检查` 与 `质量检查门槛` 通过，且分支必须与最新 `main` 同步（strict）。
  3. **禁止主分支更新**：仅 `main`；禁止直接更新，维护者 `geekMus` 仅可通过 PR 合入（bypass_mode: pull_request）。
  4. **禁止删除分支**：覆盖 `main`、`dev` 与 `releases/**/*`。
  5. **禁止强制推送**：覆盖全部分支。

### 工作流清单

- [代码质量检查](../.github/workflows/quality-checks.yml)：仅在 `dev` push 及目标为 `main` / `dev` 的 PR 时触发，不配置手动触发；`bun run check` 与 Rust 静态检查 / 单元测试（`bun run check:rust`、`bun run test`）并行执行，由 `质量检查门槛` 汇总作为合并门禁。
- [主分支包含性检查](../.github/workflows/main-inclusion.yml)：仅在目标为 `main` / `dev` 的 PR 时触发，不响应 push 且不配置手动触发。
- [合并后同步 main 到 dev](../.github/workflows/sync-main-to-dev.yml)：仅在目标为 `main` 的 PR 合并后自动同步，不配置手动触发；存在冲突时停止并提示人工处理。
- [构建并发布 Docker 镜像](../.github/workflows/publish-image.yml)：仅在 `main` 上按 `Asia/Shanghai` 日期版本发布；手动入口同样受 `github.ref == refs/heads/main` 的 job 级保护。
- [清理废弃工作流记录](../.github/workflows/cleanup-obsolete-workflow-runs.yml)：仅允许 `schedule` 与 `workflow_dispatch`，不设置分支限制，清理已从默认分支移除的工作流历史运行记录。
- 其他仓库配置：[AGENTS.md](../AGENTS.md)（项目级硬规则）、[CONTRIBUTING.md](../CONTRIBUTING.md)、[SECURITY.md](../SECURITY.md)、[Release 分类配置](../.github/release.yml)（`.github/release.yml`）。

### 工作流强制规则

新增或修改任何 GitHub Actions 工作流前，必须先阅读 [AGENTS.md](../AGENTS.md)，并遵守：

1. **手动触发**：工作流通常必须配置 `workflow_dispatch`；`quality-checks.yml`、`main-inclusion.yml` 与 `sync-main-to-dev.yml` 明确例外，不配置手动触发。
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
6. **验证与同步**：修改后运行 `bun run check:workflows` 核对触发器、job 条件、action 版本与并发配置，并同步更新相关文档；未实际运行验证时必须如实说明。

工作流行为以仓库 YAML 为准；若本页与 [AGENTS.md](../AGENTS.md) 的强制规则不一致，以 `AGENTS.md` 为准并及时修正文档。
