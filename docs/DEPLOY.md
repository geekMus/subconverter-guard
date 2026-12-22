# 部署

Subgate 以单个 Rust 二进制或 Docker 镜像运行，同一进程内提供两个相互隔离的监听面：对外转换入口与内部管理后台。普通部署推荐直接使用 GHCR 镜像（**仅构建 `linux/arm64`**，适用于 ARM64 服务器、ARM NAS、树莓派等）。如需支持其他操作系统平台或 CPU 架构（例如 `linux/amd64`、`linux/arm/v7` 等），欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 提交 issue 反馈需求。

---

## 1. 镜像与标签

| 项 | 说明 |
| --- | --- |
| 镜像 | `ghcr.io/geekmus/subgate` |
| 架构 | 仅 `linux/arm64` |
| 默认标签 | `latest` |
| 版本标签 | `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`（例如 `2026.12.19`、`2026.12.19.1`） |
| 发布分支 | 仅 `main`；合并后由发布工作流自动检查、测试并发布 |

```bash
docker pull ghcr.io/geekmus/subgate:latest
```

版本号由 `.github/workflows/publish-image.yml` 按 `Asia/Shanghai` 当天日期自动计算，无需手动维护；发布前会读取 GHCR 版本标签并拒绝回退。首次发布后如 GHCR 包默认为私有，请在仓库 Packages 设置中确认可见性为 Public（私有镜像需先 `docker login ghcr.io`）。发布细节见 [operations.md](operations.md)。

---

## 2. Docker Compose（推荐）

仓库内置的 `docker-compose.yml` 默认拉取该镜像并完成以下配置，无需额外叠加文件或环境变量：

- 发布转换入口 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}:${PORT:-27100}` 与仅宿主机回环可访问的管理后台 `127.0.0.1:${ADMIN_PORT:-27101}:${ADMIN_PORT:-27101}`；
- 使用 `./data:/data` 宿主机路径挂载持久化数据库与配置；首次启动后端列表为空，不会自动创建默认后端；
- 以读写（rw）权限挂载本机 Docker socket（`${DOCKER_SOCKET_PATH:-/var/run/docker.sock}:/var/run/docker.sock:rw`）；启动后自动检测为 `unix:///var/run/docker.sock` 并连接，默认容器网络自动识别，无需填写连接地址或网络，后台「转换器」开箱即可安装、更新与回滚 subconverter 容器。

```bash
# 可选：cp .env.example .env 后按需修改端口、时区等；ADMIN_PASSWORD 留空会自动生成随机密码并输出到日志
docker compose up -d

# 未设置 ADMIN_PASSWORD 时，从容器日志查看随机初始密码
docker compose logs subgate 2>&1 | grep "generated random admin password"
```

启动后：

- 订阅转换入口：`http://<host>:27100/sub?target=clash&url=...`（管理路径在此端口不可达）
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅宿主机本机可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server` 后打开）
- 首次登录使用日志中的随机初始密码（或 `.env` 中设置的 `ADMIN_PASSWORD`）；登录后请在「系统」页修改管理密码，修改后的密码以加盐哈希保存在数据库，后续启动不会再次生成随机密码。
- Docker 连接：挂载容器内 `/var/run/docker.sock` 后会自动检测并连接，无需配置。连接地址优先级为：**已挂载的本机 socket > 后台/API 保存的手动地址 > `DOCKER_API_URL` > `DOCKER_HOST`**；默认容器网络自动识别，无需在后台设置。仅远程 Docker 或 `docker-socket-proxy` 加固层需要通过 `.env` 提供连接地址（支持 `unix://`、`tcp://`、`http(s)://`）；`DOCKER_SOCKET_PATH` 用于覆盖宿主机 socket 路径。

> **挂载权限与安全提示**：直连本机 socket 必须使用**读写（rw）**权限；Docker 挂载只有读写（rw）和只读（ro），没有只写，且只读（ro）不能阻止 Docker API 写入，不要依赖只读挂载来限制权限。挂载 `/var/run/docker.sock` 后，Subgate 容器拥有与宿主机 root 等价的 Docker 控制权限，仅应在可信环境使用；不需要后台托管转换器时删除 `docker-compose.yml` 中挂载 `docker.sock` 的那一行即可。如需保留托管功能但降低权限，可改用受限 `docker-socket-proxy` 加固层（需要 Docker Compose v2.24+ 以支持 `!override` 移除默认 socket 挂载）：
>
> ```bash
> docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
> ```
>
> 加固层只在内网暴露代理端口 `2375`，并注入 `DOCKER_API_URL=http://docker-socket-proxy:2375`；代理容器按 `docker-socket-proxy` 官方用法只读挂载 `docker.sock`，实际允许的写操作由代理的 API 白名单控制（Subgate 容器本身不挂载 socket）。不要将 Docker API 或代理端口发布到宿主机 / 公网。

如仅通过反向代理或 Docker 内网访问、不希望发布宿主机端口，可删除 `docker-compose.yml` 的 `ports` 段；端口可通过 `.env` 的 `PUBLIC_BIND` / `PORT` / `ADMIN_PORT` 调整。如管理后台必须由内网其他机器直接访问，请将管理端口绑定限制到具体内网网卡地址（如 `192.168.1.10:${ADMIN_PORT:-27101}:${ADMIN_PORT:-27101}`）并配置防火墙来源白名单，切勿发布为 `0.0.0.0:27101`。

---

## 3. 直接使用 docker run

不使用 Compose 时（假设已有可访问的 subconverter 后端服务）。镜像已内置默认环境变量（含 `TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock`），声明 `EXPOSE 27100 27101` 但不声明 `VOLUME`；`EXPOSE` 仅用于容器与面板识别容器内端口（DPanel 列表会显示「内部:2」），**端口仍需显式传入 `-p` 才会映射到宿主机**；**请务必使用宿主机路径挂载（bind mount）持久化数据到 `/data`**。挂载 Docker socket 后即可在后台托管转换器，无需配置 `DOCKER_API_URL`：

```bash
# 准备宿主机数据目录（使用绝对路径或 $PWD/data 这类明确路径）
mkdir -p /opt/subgate/data

docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest

# 首次启动未设置 ADMIN_PASSWORD 时，从日志查看随机初始密码
docker logs subgate 2>&1 | grep "generated random admin password"
```

- **Docker 自动连接**：以读写（rw）权限挂载 `/var/run/docker.sock` 后会自动检测为 `unix:///var/run/docker.sock` 并连接，默认容器网络自动识别，无需填写连接地址或网络；未挂载本机 socket 时，可显式传入 `-e DOCKER_API_URL=...`（支持 `unix://`、`npipe:////./pipe/docker_engine`（Windows Docker Desktop）、`tcp://`、`http(s)://`）或 `-e DOCKER_HOST=...`。如不需要托管转换器或不希望授予 Docker 控制权限，删除 `-v /var/run/docker.sock:/var/run/docker.sock:rw` 一行即可。
- `ADMIN_PASSWORD` 完全可选：不设置时自动生成随机初始密码并打印到容器日志；也可在后台「系统」页修改管理密码，修改后持久化到数据库。如确实需要固定初始密码，可额外传入 `-e ADMIN_PASSWORD='<强密码>'`；后台修改密码后以数据库中的密码为准。
- 数据持久化建议映射宿主机路径到 `/data`（例如 `-v /opt/subgate/data:/data` 或 `-v "$PWD/data:/data"`）；镜像未声明 `/data` 卷，未传 `-v` 时数据保存在容器可写层，重建容器会丢失且不便于迁移备份。删除或更换宿主机目录会丢失数据库、配置和已修改的密码。
- 如忘记管理员密码，可在服务端或容器内执行 `subgate set-admin-password '新密码'`（或省略参数从标准输入读取，例如 `printf '%s\n' '新密码' | docker compose exec -T subgate subgate set-admin-password`）。命令会更新数据库中的密码哈希、撤销持久登录令牌并关闭两步验证（TOTP），执行后重启 subgate 进程或容器生效；已登录时仍推荐在后台「系统 → 管理密码」修改。
- 安全提示：挂载 Docker socket 等同于授予容器宿主机 root 级 Docker 控制权限，请仅在可信环境使用；如需最小权限，改用 `docker run` 时不要挂载 socket，或使用 `docker-compose.managed.yml` 的受限 socket 代理方案。

---

## 4. 镜像默认值与 DPanel / Portainer 部署

镜像仅内置以下环境变量默认值，可直接使用或按需覆盖：

| 项目 | 镜像默认值 | 说明 |
| --- | --- | --- |
| 环境变量 | `HOST=0.0.0.0`、`PORT=27100`、`ADMIN_HOST=0.0.0.0`、`ADMIN_PORT=27101`、`DATA_DIR=/data`、`TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock` | 可直接使用或按需覆盖 |

镜像声明 `EXPOSE 27100 27101` 以便 DPanel 等面板在容器列表显示「内部:2」，但**不声明 `VOLUME`**，避免面板在只填写容器名称时自动生成默认挂载目录。注意：DPanel 单容器创建选中镜像时会按 `EXPOSE` 自动预填两行端口且宿主机端口留空，直接创建会被 Docker 随机分配宿主机端口——请在创建时删除不需要的端口行，或手动填写固定宿主机端口；端口与挂载路径的推荐值见下表：

| 项目 | 容器内路径 / 端口 | 宿主机映射建议 |
| --- | --- | --- |
| 公网转换入口 | `27100/tcp` | 按需映射，例如 `0.0.0.0:27100 -> 27100` |
| 管理后台 | `27101/tcp` | 建议仅回环映射，例如 `127.0.0.1:27101 -> 27101` |
| 数据目录 | `/data` | 推荐 bind mount，例如 `/opt/subgate/data -> /data`；未映射时数据写入容器可写层，重建容器会丢失 |
| Docker socket | `/var/run/docker.sock` | 转换器托管必需，**权限必须选择读写（rw）**，例如 `/var/run/docker.sock -> /var/run/docker.sock:rw`（DPanel / Portainer 两侧路径都填 `/var/run/docker.sock`，权限选「读写」；Docker 挂载没有只写模式，只读 `ro` 不能限制 Docker API 写入） |

> 完成 `/var/run/docker.sock` 的读写挂载并重启容器后，Subgate 会自动检测并连接，默认容器网络自动识别，无需再填写 Docker 连接地址或网络。若未填写该宿主机映射，容器仍可启动，但访问「转换器」页会提示 Docker socket 未挂载。单容器创建时 DPanel / Portainer 无法从镜像元数据读取固定宿主机端口建议，请删除预填的端口行或手动填写固定映射（如 `27100 -> 27100`、`127.0.0.1:27101 -> 27101`）；如需自动预设固定端口与挂载，可使用 DPanel 的 Compose 功能部署仓库 `docker-compose.yml`（已显式配置端口、读写 `docker.sock` 与 `./data` 映射，可在其中自行调整或删除）。

完整环境变量（防护、请求限流、IP 归属地、订阅快照、告警、Docker 托管等）与默认值见 [GUIDE.md](GUIDE.md) 第 4 节，示例文件见 [.env.example](../.env.example)。

---

## 5. 反向代理与安全边界

- **只暴露转换入口**：公网只需发布 `HOST:PORT`（默认 `27100`）并建议在入口前再套一层 HTTPS 反向代理；该端口不提供 `/admin`、`/api/admin/*`、`/metrics`，并对 `/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 返回 403。
- **管理端口隔离**：管理后台、管理 API 与 `/metrics` 仅监听 `ADMIN_HOST:ADMIN_PORT`（默认 `127.0.0.1:27101`）；不要将管理端口暴露到公网，也不要让公网反向代理转发到 `27101`。远程管理优先使用 SSH 端口转发。
- **真实客户端 IP**：前方有 Nginx / Cloudflare / Caddy 时，在后台「设置 → 访问防护 → 反向代理 IP 透传」开启“信任反向代理请求头”，并只填写实际代理的精确 IP / CIDR（默认可信代理仅 `127.0.0.1,::1`，避免整段私网伪造客户端 IP）；同时确保代理层清理或覆盖客户端传入的转发头。
- **上游隔离**：确保 `subconverter` 的 `25500` 端口仅监听内网 / 本机，防止绕过网关直接访问。
- **数据敏感性**：请求日志记录明文订阅地址，订阅快照包含节点服务器、UUID / 密码等敏感配置；请合理设置 `LOG_RETENTION_DAYS` 与 `SNAPSHOT_RETENTION_DAYS`，建议配置 `SUBGATE_SECRET_KEY` 加密落库（丢失密钥会导致旧 Token / 已加密快照无法解密），并限制数据库文件与备份的访问范围。
- **Docker 权限**：默认以读写（rw）挂载 `/var/run/docker.sock` 或使用 `docker-socket-proxy` 都具备创建、启动、停止、删除容器的权限，仅在可信环境使用；不要将 Docker API / 代理端口映射到宿主机或公网；直连挂载不要使用只读（ro）冒充降权（只读无法限制 Docker API 写入），只写模式不存在。

---

## 6. 升级与回滚

升级前建议先复制数据目录（`./data` 或 `/opt/subgate/data`）中的数据库文件，切勿为了升级删除持久化数据。

使用 Compose 时：

```bash
docker compose pull
docker compose up -d
```

使用 `docker run` 时：保留原有 `-p`、`-v` 与环境变量重新运行新镜像；已部署容器的完整更新命令与版本标签说明见 [operations.md](operations.md)。

回滚时将镜像标签改回之前的日期版本（如 `ghcr.io/geekmus/subgate:2026.12.19`）重新创建容器即可；数据库结构升级通常向前兼容，但跨较大版本回滚前建议保留对应备份。`SUBGATE_SECRET_KEY` 必须保持不变，否则已加密的 Token 与订阅快照无法解密。
