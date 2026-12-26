# 部署指南

Subgate 以单进程双端口运行，推荐使用 GHCR 多架构镜像 `ghcr.io/geekmus/subgate:latest`（支持 `linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`）。

> 初始管理密码：`password`（未设置 `ADMIN_PASSWORD` 时生效；首次登录后请立即修改）。
> 忘记密码可执行 `subgate set-admin-password`（Docker 内：`docker exec -it subgate subgate set-admin-password`）。

## 1. Docker Compose（推荐）

```bash
# 可选：cp .env.example .env 按需调整端口与时区
docker compose up -d
```

默认配置说明：
- 公网入口：`0.0.0.0:27100`；管理后台：`127.0.0.1:27101`（仅回环，远程用 `ssh -L 27101:127.0.0.1:27101 user@server`）。
- 持久化：`./data:/data` 保存 `subgate.db` 与加密密钥 `db.key`。
- 托管转换器：默认读写挂载 `/var/run/docker.sock`，自动检测 Docker 与网络。首次启动后端池为空，请登录后台安装托管转换器或添加外部后端。

**Docker 权限加固**：挂载 `docker.sock` 等同宿主机 root 权限。不需要托管转换器时直接删除该卷挂载；需降低权限时叠加受限代理层（需 Docker Compose v2.24+）：

```bash
docker compose -f docker-compose.yml -f docker-compose.managed.yml up -d
```

## 2. 直接使用 `docker run`

镜像内置 `HOST=0.0.0.0`、`PORT=27100`、`ADMIN_HOST=0.0.0.0`、`ADMIN_PORT=27101`、`DATA_DIR=/data`、`TZ=Asia/Shanghai`，声明 `EXPOSE 27100 27101` 且不声明 `VOLUME`。请使用宿主机 bind mount 持久化 `/data`：

```bash
mkdir -p /opt/subgate/data
docker run -d --name subgate --restart unless-stopped \
  -p 27100:27100 \
  -p 127.0.0.1:27101:27101 \
  -v /opt/subgate/data:/data \
  -v /var/run/docker.sock:/var/run/docker.sock:rw \
  ghcr.io/geekmus/subgate:latest
```

在 DPanel / Portainer 中部署时，请手动指定固定宿主机端口（不要留空随机分配），管理口绑定 `127.0.0.1`，并按需以读写（rw）挂载 `/var/run/docker.sock`。

## 3. OpenClash / Fake-IP 环境

宿主机开启 Fake-IP 时，容器继承宿主机 DNS 会解析出 `198.18.0.0/15` 等合成地址，若容器未走代理网络会导致抓取失败。优先在 Compose 中为容器指定真实 DNS（或在 `docker run` 加 `--dns 223.5.5.5 --dns 119.29.29.29`）：

```yaml
services:
  subgate:
    dns:
      - 223.5.5.5
      - 119.29.29.29
```

验证：`docker exec subgate getent hosts raw.githubusercontent.com` 返回真实公网 IP 即生效。若 53 端口被劫持，改为在后台「系统 → 网络设置」配置宿主机代理地址（如 `http://<宿主机IP>:<端口>` 或 `socks5h://...`）。托管转换器实例也可单独配置 DNS。

## 4. 反向代理与安全边界

- **只反代公网端口（27100）**：前置 HTTPS；管理口（27101）禁止暴露到公网或被公网反代转发。
- **真实客户端 IP**：在后台「安全 → 防护与日志」开启反代透传，并按精确 IP/CIDR 配置可信代理（默认 `127.0.0.1,::1`），同时在代理层清理客户端伪造的转发头。
- **上游隔离**：外部 `subconverter`（25500）仅监听内网或本机。
- **节点脱敏回调**：开启节点脱敏后，后端必须能访问 `NODE_MASK_PUBLIC_BASE_URL` 下的 `/__sg/f/<token>`；反代需放行并禁用缓存/WAF/验证码。托管 Docker 容器不能访问 `127.0.0.1`，请填容器可达地址。
- **密钥与备份**：`subgate.db` 必须与同目录 `db.key` 一并备份；如设置了 `SUBGATE_SECRET_KEY` 也须保持不变，否则已加密字段无法解密。

## 5. 升级与回滚

升级前先备份 `/data`（含 `subgate.db` 与 `db.key`）：

```bash
docker compose pull && docker compose up -d
```

回滚时将镜像标签改为具体日期版本（如 `ghcr.io/geekmus/subgate:2026.12.19`）重建容器即可。更多运维说明见 [operations.md](operations.md)。
