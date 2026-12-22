# 运维与发布

> 镜像发布、日期版本规则、已部署容器更新、内置转换器托管运维，以及 GitHub 仓库与工作流规范。首次部署见 [DEPLOY.md](DEPLOY.md)，功能与配置见 [GUIDE.md](GUIDE.md)。

---

## 1. Docker 镜像与版本

- 镜像：`ghcr.io/geekmus/subgate`
- 默认标签：`latest`
- 架构：仅 `linux/arm64`；如需支持其他操作系统平台或 CPU 架构（例如 `linux/amd64`、`linux/arm/v7` 等），欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 提交 issue 反馈需求
- 版本来源：由发布工作流自动计算，格式 `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`（例如 `2026.12.19`、`2026.12.19.1`），无需手动维护版本号（`package.json` 不再声明 `version`）。
- 自动发布：合并到 `main` 且改动涉及会进入镜像的代码或构建输入（`server/**`、`src/**`、`index.html`、`package.json`、`bun.lock`、`Cargo.toml`、`Cargo.lock`、`build.rs`、`Dockerfile`、`vite.config.ts`、`tsconfig*.json`）时触发；仅文档、规则、Compose 配置或工作流本身变更不会触发镜像构建。也可在 GitHub Actions 页面选择 `main` 手动运行 `publish-image.yml`（非 `main` 引用不会执行任何 job）。
- 发布时区：`Asia/Shanghai`。以当天日期作为基础版本；同一天已有发布时自动递增修订号（`.1`、`.2`…）。
- 发布前检查：
  1. 计算 `Asia/Shanghai` 当天日期版本；
  2. 通过 GHCR 版本标签列表（`tags/list`）读取最新日期版本；
  3. 同一天已有版本时自动递增修订号；拒绝发布早于当前发布日的版本；仅有旧格式标签（如 `main`、`latest`）时自动迁移到当天版本；
  4. 运行 `bun run check` 与 `bun run test`，全部通过后才构建镜像。
- 发布结果：推送镜像标签 `ghcr.io/geekmus/subgate:<version>` 与 `latest`，通过构建参数 `APP_VERSION`、`APP_COMMIT`、`APP_BRANCH` 注入镜像内的 `/version` 与后台版本信息，并写入 OCI labels 与 manifest annotations。

### 发布新版本

1. 在 `dev` 完成改动并通过 Pull Request 合入 `main`；无需提前维护版本号，合并后由发布工作流自动计算当天日期版本（同一天多次合入自动递增 `.1`、`.2`…）。
2. 仅文档、规则、Compose 配置、工作流本身或其他不被镜像包含的变更合并到 `main` 不会触发构建；需要重新发布时可在 Actions 页面选择 `main` 手动运行 `publish-image.yml`。
3. 如工作流执行失败，修复后重新合入或在 Actions 页面选择 `main` 手动运行即可；发布前会再次与 GHCR 已有版本标签比较，不会回退或覆盖更高版本。
4. 发布前请在 `main` 保留必需检查通过的状态；首次发布后如 GHCR 包为私有，请在 Packages 设置中确认可见性。

具体发布工作流见 [.github/workflows/publish-image.yml](../.github/workflows/publish-image.yml)。

---

## 2. 更新已部署容器

使用仓库的 Compose 配置时（`ADMIN_PASSWORD` 可留空；未设置时默认管理密码为 `password`，首次登录后请立即修改）：

```bash
# 可选：cp .env.example .env 后按需修改端口、时区等配置
docker compose up -d
# 未设置 ADMIN_PASSWORD 时默认管理密码为 `password`，首次登录后请立即在「系统 → 管理密码」修改
```

`docker-compose.yml` 默认已发布转换入口（`${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}`）与管理后台回环端口（`127.0.0.1:${ADMIN_PORT:-27101}`），并以读写（rw）权限挂载 `/var/run/docker.sock`，使转换器托管开箱即用（自动检测为 `unix:///var/run/docker.sock` 并连接，默认容器网络自动识别，无需填写地址或网络）。首次启动后端列表为空，不会自动创建默认后端；请登录后台在「后端」页添加后端，或在「转换器」页通过 Docker 安装托管转换器。

直接使用 `docker run`（镜像内置 `ENV TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock`，声明 `EXPOSE 27100 27101` 用于 DPanel 等面板显示内部端口、不声明 `VOLUME`；注意显式传入端口映射并保留原有数据目录与额外环境变量，**推荐使用宿主机路径映射到 `/data`**，Docker socket 必须以**读写（rw）**权限挂载）：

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

不要为了升级而删除持久化数据；升级前建议先复制路径映射目录中的数据库文件。未设置 `ADMIN_PASSWORD` 时默认管理密码为 `password`，启动日志与后台会提醒修改；首次登录后请在「系统 → 管理密码」中修改，修改后的密码以加盐哈希保存在数据库。管理后台默认仅建议监听本机回环 `127.0.0.1:27101`，远程管理优先使用 SSH 端口转发；更完整的部署、环境变量默认值与安全边界说明见 [DEPLOY.md](DEPLOY.md) 与 [GUIDE.md](GUIDE.md)。

---

## 3. 内置转换器托管运维

管理后台「转换器」页支持直接托管安装 / 更新 / 回滚 subconverter 转换器容器（目前仅支持 subconverter 引擎）。基础 `docker-compose.yml` 以读写（rw）权限挂载本机 `/var/run/docker.sock`，Subgate 启动后自动检测为 `unix:///var/run/docker.sock` 并连接，默认容器网络自动识别，无需设置 `DOCKER_API_URL` 或填写连接地址/网络。Docker 挂载只有读写（rw）和只读（ro），没有只写；直连必须使用读写，只读不能限制 Docker API 写入。仅远程 Docker 或 `docker-socket-proxy` 加固层需要通过环境变量 `DOCKER_API_URL` / `DOCKER_HOST`（支持 `unix://`、`npipe://`、`tcp://`、`http(s)://`）提供回退地址。

如需改用受限 `docker-socket-proxy` 加固（需要 Docker Compose v2.24+ 以支持 `!override` 移除基础配置中默认的 socket 挂载）：

```bash
docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
```

- 加固层会启动 `docker-socket-proxy`（仅内网 `expose` 2375，不发布宿主机端口），通过 `!override` 移除 `subgate` 直接挂载的 `docker.sock`，并向 `subgate` 注入 `DOCKER_API_URL=http://docker-socket-proxy:2375`、`DOCKER_NETWORK`、`CONVERTER_AUTO_UPDATE_CHECK_SEC`。代理容器按官方用法只读挂载宿主机 `docker.sock`，实际允许的写操作由代理的 API 白名单控制；Subgate 容器本身不再挂载 socket。
- **安全提示**：默认挂载 `/var/run/docker.sock` 或使用 `docker-socket-proxy` 都具备创建/启动/停止/删除容器的权限（本机 socket 等同宿主机 root 权限）。仅在可信环境使用；不要将 Docker API / 代理端口映射到宿主机或公网；不需要后台托管转换器时删除基础 Compose 的 `docker.sock` 挂载行即可。代理模板已放行 `CONTAINERS`/`IMAGES`/`NETWORKS`/`DISTRIBUTION`/`POST` 以及容器启动/停止/重启所需的 `ALLOW_START`/`ALLOW_STOP`/`ALLOW_RESTARTS`/`VERSION`/`PING`，如需更严格隔离可逐项收紧并自行验证创建、启动、停止、删除与拉取流程。
- Docker 连接地址优先级为：已挂载的本机 socket > 后台/API 保存的手动地址 > `DOCKER_API_URL` > `DOCKER_HOST`；挂载 `/var/run/docker.sock`（读写 rw）后自动检测并连接，默认容器网络自动识别，后台不再提供连接地址/默认网络输入项。`GET /api/admin/converters/settings` 仍返回连接地址、来源（`dockerApiUrlSource`）与自动检测结果（`detectedDockerApiUrl`），兼容 API 仍支持 `PUT /api/admin/converters/settings` 保存手动地址（优先级低于已挂载的本机 socket），并可执行连通性测试（列出网络与解析目标网络）；网络列表同时用于实例级挂载网络选择。尚未配置 Docker 或连接检测失败时，「转换器」页仅展示连接引导（含连接状态、自动检测结果、重新检测与挂载说明），不显示单独的 Docker 连接卡片、托管实例和权重建议，连接成功后才展示完整内容。
- 每个 Docker 转换器实例可单独配置挂载网络、bind / 命名卷挂载（只读 / 读写）、端口映射（宿主机 IP 支持 IPv4 与 IPv6，宿主机端口与协议可留空）、DNS、额外 Hosts、环境变量与重启策略（`no`/`on-failure`/`always`/`unless-stopped`），并可在实例卡片「容器配置」中修改后自动重建。表单未指定项不预填默认值：端口默认只声明容器端口，宿主机 IP 与端口均留空时不映射宿主机端口且不会自动分配随机端口，填写宿主机 IP 时必须同时填写宿主机端口；挂载目录仅在用户明确填写源路径与容器内路径后才生效，不会自动创建匿名卷或随机宿主机路径；协议留空按 tcp，重启策略留空按 Docker 默认 `no`（不自动重启）。上述能力只使用容器创建参数与既有的 `/networks` 查询，`docker-socket-proxy` 无需增加 `EXEC`、`VOLUMES`、`SYSTEM` 等额外放行项；不支持 `host`/`none` 网络模式，也不支持 privileged、device/GPU、capabilities 等宿主机特权配置。
- 实例名称由用户自定义并原样用作 Docker 容器名与托管后端名（不再拼接前缀、ID 或随机后缀）；更新、回滚或重配时会先把旧容器临时重命名以释放名称，失败时恢复原容器与原名。宿主机已有同名容器时会返回名称冲突提示。
- 带固定宿主机端口的实例在更新、回滚或重配时会先停止旧容器再启动新容器以避免端口冲突，因此会短暂中断；启动失败会自动恢复旧容器。带挂载目录或端口映射时请自行确认宿主机路径、端口占用与防火墙范围；宿主机端口映射会绕过默认的「不发布任何端口」策略，仅在确有需要时配置并限制 `HostIp`。
- 托管转换器仅支持 Docker 驱动，实例配置保存在本服务 SQLite 的 `converter_instances` 表（含 `docker_config_json` 实例级容器配置），备份 / 迁移时保留数据库即可。升级前遗留的进程模式实例会在启动时标记为不可用并禁用对应托管后端，可在「转换器」页卸载后改用 Docker 重新安装。
- 托管后端（`source=managed`）由实例管理：后端页禁止修改其地址 / Token 与直接删除；请在「转换器」页卸载实例。卸载不会删除已拉取的镜像。后端页「添加后端」支持关联已部署转换器，自动展示并复用实例的地址与 Token；已自动登记的实例直接提供托管后端编辑（权重 / 启停 / 超时 / 标签），异常未登记时可通过 `POST /api/admin/converters/{id}/bind-backend` 重新绑定。
- 自动更新由后台任务按 `CONVERTER_AUTO_UPDATE_CHECK_SEC` 扫描到期实例；Docker 更新采用蓝绿流程（失败保留旧版本并清理新容器），进程更新失败自动恢复旧进程。上游镜像不兼容时可使用「回滚」。
- 镜像仓库检查更新时，Docker 驱动优先调用 Docker Engine `/distribution/{image}/json`，失败时回退镜像仓库匿名 v2 接口（支持 Docker Hub 与常见 Bearer 鉴权）；私有仓库可能需要直接执行「更新」拉取。

---

## 4. GitHub 仓库维护

### 分支与合并策略

- 长期保留分支只有 `main` 与 `dev`。所有代码、文档、配置与工作流改动都在 `dev` 进行，`main` 只通过 Pull Request 合入。
- 合并到 `main` 的 PR 会由 `sync-main-to-dev.yml` 自动把最新 `main` 合并回 `dev`；所有面向 `main` / `dev` 的 PR 都会运行 `main-inclusion.yml`，要求当前分支包含最新 `main`（兼容 Squash Merge）。
- 已在 GitHub 仓库设置中启用 5 条分支 Rulesets（均为 active，属于仓库设置而非仓库文件）：
  1. **强制 PR 合入**：仅默认分支 `main`；要求通过 Pull Request 合入，允许 merge / squash / rebase，要求解决所有 review 线程并忽略过期审批；不要求固定审批人数。
  2. **更新分支启用状态检查**：仅默认分支 `main`；要求必需检查 `主分支包含性检查` 与 `质量检查门槛` 均通过，且分支必须与最新 `main` 同步（strict）。
  3. **禁止主分支更新**：仅默认分支 `main`；禁止直接更新，维护者 `geekMus` 仅可通过 PR 合入（bypass_mode: pull_request）。
  4. **禁止删除分支**：覆盖默认分支 `main`、`dev` 与 `releases/**/*`。
  5. **禁止强制推送**：覆盖全部分支。
- 规则生效后 `main` 与 `dev` 均为受保护分支；如需查看或调整，请在 GitHub 仓库 Settings → Rules → Rulesets 页面操作。

### 工作流清单

- [代码质量检查](../.github/workflows/quality-checks.yml)：仅在 `dev` 分支 push，以及目标分支为 `main` / `dev` 的 Pull Request 时启动；不配置手动触发。代码正确性检查（`bun run check`）与 Rust 静态检查及单元测试（`bun run check:rust`、`bun run test`，使用 Rust 构建缓存）并行执行，由 `质量检查门槛` 汇总作为合并门禁。
- [主分支包含性检查](../.github/workflows/main-inclusion.yml)：仅在目标分支为 `main` / `dev` 的 Pull Request 时启动；不响应 push，也不配置手动触发。单个任务完成检出、获取 `main` 与包含性检查，兼容 Squash Merge。
- [合并后同步 main 到 dev](../.github/workflows/sync-main-to-dev.yml)：仅在目标为 `main` 的 PR 确实合并后，自动将最新 `main` 合并到 `dev`；不配置手动触发。若存在冲突会停止并提示人工处理。
- [构建并发布 Docker 镜像](../.github/workflows/publish-image.yml)：在 `main` 上按 `Asia/Shanghai` 当天日期自动计算版本并与 GHCR 版本标签比较，运行检查与测试后发布 `linux/arm64` 镜像。镜像构建使用 GitHub 原生 `ubuntu-24.04-arm` Runner（不再经过 QEMU 模拟），并通过 Rust 缓存与 Docker 依赖层缓存缩短构建时间；版本构建参数置于依赖编译层之后以避免缓存失效，发布配置使用 thin LTO 与并行 codegen，前端按需注册 Element Plus 组件并拆分 vendor 包，同时消除 Rust / Vite 编译告警与 git 初始化提示。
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
