# 部署

Subgate 以单个 Rust 二进制或 Docker 镜像运行，同一进程提供相互隔离的公网入口与管理后台。推荐使用 GHCR 镜像；`docker pull` 会按宿主平台自动选择多架构清单。

## 1. 镜像与标签

| 项 | 说明 |
| --- | --- |
| 镜像 | `ghcr.io/geekmus/subgate` |
| 架构 | `linux/amd64`（x86_64）、`linux/arm64`、`linux/386`（32 位 x86）、`linux/arm/v7`（buildx 多架构清单；amd64 / arm64 原生构建，386 / armv7 为 musl 静态交叉编译） |
| 默认标签 | `latest` |
| 版本标签 | `YYYY.MM.DD` 或同日修订 `YYYY.MM.DD.N` |
| 发布分支 | 仅 `main`；合并后由发布工作流检查、测试并发布 |

版本由 `.github/workflows/publish-image.yml` 按 `Asia/Shanghai` 当天日期计算，发布前读取 GHCR 版本标签并拒绝回退。PR 阶段由 `.github/workflows/build-image.yml` 以同一四平台矩阵只构建不推送。首次发布后如 GHCR 包为私有，请在 Packages 设置中确认可见性为 Public（私有镜像需先 `docker login ghcr.io`）。发布细节见 [operations.md](operations.md)。

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时使用；首次登录后请立即修改）。
>
> 忘记密码时执行 `subgate set-admin-password`（Docker 内：`docker exec -it subgate subgate set-admin-password`）。

## 2. Docker Compose（推荐）

仓库内置的 `docker-compose.yml` 可直接启动：

- 转换入口 `${PUBLIC_BIND:-0.0.0.0}:${PORT:-27100}:27100`；管理后台 `127.0.0.1:${ADMIN_PORT:-27101}:27101`，默认仅宿主机回环可访问。
- `./data` 挂载到 `/data` 持久化数据库与配置；首次启动后端列表为空，不会自动创建默认后端。
- 以读写权限挂载 `${DOCKER_SOCKET_PATH:-/var/run/docker.sock}:/var/run/docker.sock:rw`，自动检测并连接 Docker、识别容器网络；后台「托管转换器」可安装、更新与回滚 subconverter 容器。

```bash
# 可选：cp .env.example .env 后修改端口、时区等
docker compose up -d
```

启动后：

- 公开入口：`http://<host>:27100/sub?target=clash&url=...`，公开页 `http://<host>:27100/`。
- 管理后台：`http://127.0.0.1:27101/admin/`；远程管理推荐 `ssh -L 27101:127.0.0.1:27101 user@server`。
- 未设置 `ADMIN_PASSWORD` 时使用固定初始密码；请在首次登录后立即在「安全与维护 → 管理密码」修改。修改后的密码以加盐哈希保存，优先于环境变量。
- Docker 连接优先级：已挂载本机 socket > 后台 / API 保存的地址 > `DOCKER_API_URL` > `DOCKER_HOST`。远程 Docker 或 socket 代理通过 `.env` 提供 `unix://`、`tcp://` 或 `http(s)://` 地址。

> **安全提示**：挂载 `/var/run/docker.sock` 使 Subgate 拥有宿主机 root 级 Docker 控制权，仅应在可信环境使用。不需要托管转换器时删除 Compose 中的 socket 挂载；需要保留托管但降低权限时，使用受限 `docker-socket-proxy` 加固层：
>
> ```bash
> docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
> ```
>
> 代理仅在内网暴露 `2375`，通过 API 白名单限制写操作；不要将 Docker API 或代理端口发布到宿主机 / 公网。

如仅通过反向代理或 Docker 内网访问，可删除 Compose 的 `ports` 段。管理后台如确需内网访问，绑定到具体内网网卡并配置防火墙来源白名单，切勿发布为 `0.0.0.0:27101`。

## 3. 直接使用 docker run

镜像内置默认环境变量（`HOST=0.0.0.0`、`PORT=27100`、`ADMIN_HOST=0.0.0.0`、`ADMIN_PORT=27101`、`DATA_DIR=/data`、`TZ=Asia/Shanghai`、`DOCKER_HOST=unix:///var/run/docker.sock`），声明 `EXPOSE 27100 27101`，不声明 `VOLUME`。请用宿主机路径绑定挂载 `/data` 持久化数据：

```bash
mkdir -p /opt/subgate/data

docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest

# 未设置 ADMIN_PASSWORD 时使用固定初始密码，首次登录后请立即修改
```

- **Docker 自动连接**：rw 挂载 socket 后，启动时自动检测 `unix:///var/run/docker.sock` 并识别容器网络；未挂载仍可启动，但「托管转换器」页会提示 socket 未挂载。
- **数据持久化**：未映射 `/data` 时数据写入容器可写层，重建容器会丢失。
- **管理密码**：数据库中的哈希优先；忘记密码时可在宿主机执行 CLI 重置（见 `subgate --help` 或 [GUIDE.md](GUIDE.md)），或删除数据库后重新初始化（会丢失全部数据）。
- **安全提示**：Docker socket 等同宿主机 root 权限；不托管转换器时不要挂载。

## 4. 宿主机 DNS 与 OpenClash Fake-IP

宿主机运行 OpenClash / mihomo 等并开启 Fake-IP 时，Docker 容器默认继承宿主机 DNS，外部域名会被解析成 `198.18.0.0/15` 或 `fdfe:dcba:9876::/48` 的合成地址。Subgate 的出站校验允许这类地址通过，但如果容器流量没有接入 OpenClash 的 TUN / 代理网络，规则检验、订阅源抓取与 Webhook 仍会连接失败。

不需要修改 OpenClash，优先给容器指定真实 DNS：

```yaml
services:
  subgate:
    # 其余配置保持不变
    dns:
      - 223.5.5.5
      - 119.29.29.29
```

`docker run` 使用 `--dns 223.5.5.5 --dns 119.29.29.29`。重建容器后验证：

```bash
docker exec subgate getent hosts raw.githubusercontent.com
```

返回真实公网地址（而不是 `198.18.x`）即生效。若仍返回合成地址，说明 OpenClash 劫持了转发到 53 端口的 DNS；此时改用容器可访问的 OpenClash 代理端口，在后台「系统 → 网络设置 → 代理」填写 `http://<宿主机局域网 IP>:<mixed-port>`（或 `socks5h://...`，由代理解析域名），规则检验会随代理出口工作。托管转换器实例也可以在安装或「容器配置」中单独填写 DNS，避免实例自身解析到 Fake-IP。

## 5. DPanel / Portainer

镜像声明 `EXPOSE 27100 27101` 便于面板显示「内部:2」，但不声明 `VOLUME`，避免面板自动生成默认挂载目录。DPanel 单容器创建时会按 `EXPOSE` 预填两行端口且宿主机端口留空，直接创建会被随机分配——请删除不需要的端口行或手动填写固定端口。

| 项目 | 容器内路径 / 端口 | 宿主机映射建议 |
| --- | --- | --- |
| 公网转换入口 | `27100/tcp` | 按需映射，例如 `0.0.0.0:27100 -> 27100` |
| 管理后台 | `27101/tcp` | 建议仅回环，例如 `127.0.0.1:27101 -> 27101` |
| 数据目录 | `/data` | 推荐 bind mount，例如 `/opt/subgate/data -> /data` |
| Docker socket | `/var/run/docker.sock` | 转换器托管必需，权限选读写（rw）；两侧路径都填 `/var/run/docker.sock` |

完成 socket 读写挂载并重启后，Subgate 自动检测连接并识别容器网络；未填写该映射时仍可启动，但「托管转换器」页会提示 socket 未挂载。

完整环境变量与默认值见 [GUIDE.md](GUIDE.md) 第 3 节，示例见 [.env.example](../.env.example)。

## 6. 反向代理与安全边界

- **只暴露转换入口**：公网发布 `HOST:PORT`（默认 `27100`）并前置 HTTPS；该端口不提供 `/admin`、`/api/admin/*`、`/metrics`，并对 `/readconf` 等管理路径返回 403。
- **管理端口隔离**：管理后台、管理 API 与 `/metrics` 仅监听 `ADMIN_HOST:ADMIN_PORT`（默认 `127.0.0.1:27101`）；不要暴露到公网，也不要让公网反代转发到管理端口，远程管理优先 SSH 端口转发。
- **真实客户端 IP**：前方有 Nginx / Cloudflare / Caddy 时，在「防护与日志 → 访问防护 → 反向代理 IP 透传」开启信任并用精确 IP / CIDR 填写实际代理（默认 `127.0.0.1,::1`）；同时确保代理层清理客户端传入的转发头。
- **上游隔离**：subconverter 的 `25500` 端口应仅监听内网 / 本机，防止绕过网关直接访问。
- **节点脱敏回调**：开启节点脱敏后，后端必须能访问公开基址下的 `/__sg/f/<token>`。该路径返回请求级假订阅，无需登录且 `Cache-Control: no-store`；反向代理需放行并关闭缓存、WAF 与验证码拦截，不要限制为仅浏览器可访问。托管 Docker 转换器通常无法访问 `127.0.0.1`，请配置容器可达的宿主机网关或公网域名。
- **数据与 Docker 权限**：请求日志记录明文订阅链接、域名与订阅 ID，以及节点数量与流量 / 到期摘要；请合理设置保留天数、备份范围，并建议配置 `SUBGATE_SECRET_KEY` 加密后端 Token 与 TOTP 密钥。不要将 Docker API、管理端口或数据库暴露到公网。

## 7. 升级与回滚

升级前建议复制数据目录中的数据库文件，切勿删除持久化数据。

```bash
docker compose pull
docker compose up -d
```

使用 `docker run` 时保留原有 `-p`、`-v` 与环境变量，重新运行新镜像。回滚时将镜像标签改回先前的日期版本（如 `ghcr.io/geekmus/subgate:2026.12.19`）重新创建容器；数据库结构升级通常向前兼容，跨较大版本回滚前请保留对应备份。`SUBGATE_SECRET_KEY` 必须保持不变，否则已加密的 Token 与 TOTP 密钥无法解密。

公告与规则保存在数据库设置中，升级不需要额外迁移；旧版预设规则名称会在启动时一次性迁移。完整更新步骤见 [operations.md](operations.md)。
