# 部署

Subgate 以单个 Rust 二进制或 Docker 镜像运行，同一进程提供相互隔离的公网转换入口与管理后台。推荐直接使用 GHCR 镜像（**多架构清单：`linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`**，覆盖 x86_64 服务器 / NAS、ARM64 服务器与树莓派 4/5、32 位 x86 与树莓派 2/3 等设备，`docker pull` 自动匹配当前平台）；如需 `linux/arm/v6` 等其他架构，欢迎通过 [GitHub Issues](https://github.com/geekMus/subgate/issues) 反馈。

---

## 1. 镜像与标签

| 项 | 说明 |
| --- | --- |
| 镜像 | `ghcr.io/geekmus/subgate` |
| 架构 | `linux/amd64`（x86_64）、`linux/arm64`、`linux/386`（32 位 x86）、`linux/arm/v7`（同一标签下的 buildx 多架构清单，按宿主平台自动选择；amd64 / arm64 原生构建，386 / armv7 为 musl 静态交叉编译） |
| 默认标签 | `latest` |
| 版本标签 | `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N`（例如 `2026.12.19`、`2026.12.19.1`） |
| 发布分支 | 仅 `main`；合并后由发布工作流自动检查、测试并发布 |

版本号由 `.github/workflows/publish-image.yml` 按 `Asia/Shanghai` 当天日期自动计算，无需手动维护；发布前读取 GHCR 版本标签并拒绝回退。PR 阶段由 `.github/workflows/build-image.yml` 以同一四平台矩阵只构建不推送，合并前即可发现架构相关问题。首次发布后如 GHCR 包为私有，请在 Packages 设置中确认可见性为 Public（私有镜像需先 `docker login ghcr.io`）。发布细节见 [operations.md](operations.md)。

---

## 2. Docker Compose（推荐）

仓库内置的 `docker-compose.yml` 可直接启动：

- 发布转换入口 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}:${PORT:-27100}` 与仅宿主机回环可访问的管理后台 `127.0.0.1:${ADMIN_PORT:-27101}:${ADMIN_PORT:-27101}`；
- 将 `./data` 挂载到 `/data` 持久化数据库与配置；首次启动后端列表为空，不会自动创建默认后端；
- 以读写（rw）权限挂载本机 Docker socket（`${DOCKER_SOCKET_PATH:-/var/run/docker.sock}:/var/run/docker.sock:rw`），自动检测并连接 `unix:///var/run/docker.sock`、自动识别容器网络，后台「托管转换器」开箱即可安装、更新与回滚 subconverter 容器。

```bash
# 可选：cp .env.example .env 后按需修改端口、时区等；ADMIN_PASSWORD 留空时默认使用固定初始密码 `password`
docker compose up -d
```

启动后：

- 订阅转换入口：`http://<host>:27100/sub?target=clash&url=...`（管理路径在此端口不可达）
- 管理后台：`http://127.0.0.1:27101/admin/`（默认仅宿主机本机可访问；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server`）
- 首次登录使用默认管理密码 `password`（或 `.env` 中设置的 `ADMIN_PASSWORD`）；请在首次登录后立即在「安全与维护 → 管理密码」修改，修改后的密码以加盐哈希保存并优先于环境变量与默认值，启动日志和后台会持续提醒直到完成修改。
- Docker 连接地址优先级为：**已挂载本机 socket > 后台 / API 保存的手动地址 > `DOCKER_API_URL` > `DOCKER_HOST`**；仅远程 Docker 或 `docker-socket-proxy` 加固层需要通过 `.env` 提供连接地址（支持 `unix://`、`tcp://`、`http(s)://`）。

> **安全提示**：挂载 `/var/run/docker.sock` 使 Subgate 拥有与宿主机 root 等价的 Docker 控制权限，仅应在可信环境使用；不需要托管转换器时删除 `docker-compose.yml` 中的 socket 挂载行。Docker 挂载只有读写（rw）和只读（ro），没有只写，只读不能限制 Docker API 写入，直连必须使用 rw。如需保留托管但降低权限，可改用受限 `docker-socket-proxy` 加固层（需要 Docker Compose v2.24+ 支持 `!override`）：
>
> ```bash
> docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
> ```
>
> 代理仅在内网暴露 `2375` 并注入 `DOCKER_API_URL=http://docker-socket-proxy:2375`，允许的写操作由代理 API 白名单控制；不要将 Docker API 或代理端口发布到宿主机 / 公网。

如仅通过反向代理或 Docker 内网访问，可删除 `docker-compose.yml` 的 `ports` 段；端口可通过 `.env` 的 `PUBLIC_BIND` / `PORT` / `ADMIN_PORT` 调整。管理后台如必须由内网其他机器访问，请绑定到具体内网网卡并配置防火墙来源白名单，切勿发布为 `0.0.0.0:27101`。

---

## 3. 直接使用 docker run

镜像内置默认环境变量（含 `TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock`），声明 `EXPOSE 27100 27101` 但不声明 `VOLUME`：`EXPOSE` 仅供面板识别容器内端口（DPanel 显示「内部:2」），端口仍需 `-p` 映射；请使用宿主机路径绑定挂载 `/data` 持久化数据。挂载 Docker socket 后即可在后台托管转换器：

```bash
mkdir -p /opt/subgate/data

docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest

# 未设置 ADMIN_PASSWORD 时默认管理密码为 `password`，首次登录后请立即修改
```

- **Docker 自动连接**：rw 挂载 `/var/run/docker.sock` 后自动检测并连接，默认网络自动识别；未挂载本机 socket 时可显式传入 `-e DOCKER_API_URL=...`（支持 `unix://`、`npipe:////./pipe/docker_engine`（Windows Docker Desktop）、`tcp://`、`http(s)://`）或 `-e DOCKER_HOST=...`。不需要托管转换器时删除 socket 挂载行即可。
- **管理密码**：`ADMIN_PASSWORD` 可选；未设置时使用固定初始密码 `password`，首次登录后请在「安全与维护 → 管理密码」修改，修改后的密码以加盐哈希持久化并优先于环境变量 / 默认值。也可通过 `-e ADMIN_PASSWORD='<强密码>'` 设置初始密码。
- **数据持久化**：建议将宿主机路径映射到 `/data`（如 `/opt/subgate/data` 或 `$PWD/data`）；未传 `-v` 时数据保存在容器可写层，重建容器会丢失，删除或更换宿主机目录同样会丢失数据库、配置与已修改的密码。
- **重置管理员密码**：在服务端或容器内执行 `subgate set-admin-password '新密码'`（省略参数从标准输入读取，例如 `printf '%s\n' '新密码' | docker compose exec -T subgate subgate set-admin-password`）。命令会更新密码哈希、撤销持久登录令牌并关闭 TOTP 两步验证，执行后重启 subgate 进程或容器生效；已登录时仍推荐在后台修改。
- **安全提示**：挂载 Docker socket 等同宿主机 root 级 Docker 控制权限；最小权限部署请勿挂载 socket，或使用受限 `docker-socket-proxy` 方案。

---

## 4. 镜像默认值与 DPanel / Portainer 部署

镜像仅内置以下环境变量默认值，可直接使用或覆盖：

| 项目 | 镜像默认值 | 说明 |
| --- | --- | --- |
| 环境变量 | `HOST=0.0.0.0`、`PORT=27100`、`ADMIN_HOST=0.0.0.0`、`ADMIN_PORT=27101`、`DATA_DIR=/data`、`TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock` | 可直接使用或按需覆盖 |

镜像声明 `EXPOSE 27100 27101` 以便面板显示「内部:2」，但**不声明 `VOLUME`**，避免面板在仅填写容器名称时自动生成默认挂载目录。DPanel 单容器创建选中镜像时会按 `EXPOSE` 自动预填两行端口且宿主机端口留空，直接创建会被随机分配宿主机端口——请删除不需要的端口行或手动填写固定端口：

| 项目 | 容器内路径 / 端口 | 宿主机映射建议 |
| --- | --- | --- |
| 公网转换入口 | `27100/tcp` | 按需映射，例如 `0.0.0.0:27100 -> 27100` |
| 管理后台 | `27101/tcp` | 建议仅回环映射，例如 `127.0.0.1:27101 -> 27101` |
| 数据目录 | `/data` | 推荐 bind mount，例如 `/opt/subgate/data -> /data`；未映射时数据写入容器可写层，重建容器会丢失 |
| Docker socket | `/var/run/docker.sock` | 转换器托管必需，权限选读写（rw）；DPanel / Portainer 两侧路径都填 `/var/run/docker.sock`（ro 不能限制 Docker API 写入，只写模式不存在） |

> 完成 `/var/run/docker.sock` 读写挂载并重启容器后，Subgate 自动检测连接并识别容器网络；未填写该映射时仍可启动，但「托管转换器」页会提示 socket 未挂载。单容器创建时面板无法读取固定宿主机端口建议，请手动填写或改用 Compose 部署仓库 `docker-compose.yml`。

完整环境变量（防护、限流、归属地、告警、Docker 托管等）与默认值见 [GUIDE.md](GUIDE.md) 第 3 节，示例见 [.env.example](../.env.example)。

---

## 5. 反向代理与安全边界

- **只暴露转换入口**：公网发布 `HOST:PORT`（默认 `27100`）并建议前置 HTTPS 反向代理；该端口不提供 `/admin`、`/api/admin/*`、`/metrics`，并对 `/readconf`、`/updateconf`、`/refreshrules`、`/flushcache` 返回 403。
- **管理端口隔离**：管理后台、管理 API 与 `/metrics` 仅监听 `ADMIN_HOST:ADMIN_PORT`（默认 `127.0.0.1:27101`）；不要暴露到公网，也不要让公网反向代理转发到 `27101`，远程管理优先 SSH 端口转发。
- **真实客户端 IP**：前方有 Nginx / Cloudflare / Caddy 时，在后台「防护与日志 → 访问防护 → 反向代理 IP 透传」开启信任并用精确 IP / CIDR 填写实际代理（默认 `127.0.0.1,::1`）；同时确保代理层清理或覆盖客户端传入的转发头。
- **上游隔离**：`subconverter` 的 `25500` 端口应仅监听内网 / 本机，防止绕过网关直接访问。
- **节点脱敏回调**：开启节点脱敏模式后，后端 subconverter 必须能访问到后台配置的公开基础地址下的 `/__sg/f/<token>` 路径；该路径只返回请求级假订阅，无需登录且响应 `Cache-Control: no-store`。若前置 Nginx / Caddy / Cloudflare 等反向代理，请放行该路径、关闭缓存与 WAF/验证码拦截；不要把它限制为仅浏览器可访问。托管 Docker 转换器通常无法访问 `127.0.0.1`，请配置容器可达的宿主机网关地址或公网域名。
- **数据与 Docker 权限**：请求日志记录明文订阅链接（以及从地址提取的域名与订阅 ID），并记录解析后的节点数量与流量 / 到期信息（不保存节点内容或完整响应原文）；请合理设置日志保留天数、备份访问范围，并建议配置 `SUBGATE_SECRET_KEY` 加密后端 Token 与 TOTP 密钥（丢失密钥会导致旧数据无法解密）。旧版本遗留的订阅快照表不再被读取或写入，如无需保留请先备份再清理。默认挂载 Docker socket 或使用 socket 代理均具备创建 / 启动 / 停止 / 删除容器权限，仅应在可信环境使用且不要暴露管理端口或代理端口。

---

## 6. 升级与回滚

升级前建议复制数据目录中的数据库文件，切勿为升级删除持久化数据。Compose 部署执行：

```bash
docker compose pull
docker compose up -d
```

使用 `docker run` 时保留原有 `-p`、`-v` 与环境变量并重新运行新镜像；完整更新步骤见 [operations.md](operations.md)。回滚时将镜像标签改回先前的日期版本（如 `ghcr.io/geekmus/subgate:2026.12.19`）重新创建容器即可；数据库结构升级通常向前兼容，跨较大版本回滚前建议保留对应备份。`SUBGATE_SECRET_KEY` 必须保持不变，否则已加密的 Token 与 TOTP 密钥无法解密。
