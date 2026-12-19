# subconverter-guard

为 [tindy2013/subconverter](https://github.com/tindy2013/subconverter) 设计的高性能、极低内存占用的前置监控网关、请求审计与黑名单管理后台。

- **后端**：**Rust**（`axum` + `tokio` + `reqwest` + `rusqlite bundled` + `rust-embed`）
- **前端**：**Vue 3 + TypeScript + Vite + Tailwind CSS v4**（使用 Bun 安装依赖与构建，**编译期直接嵌入单个 Rust 二进制**）
- **运行形态**：单个静态二进制文件 + 极小 Alpine Docker 镜像，零 GC 开销，无外部数据库依赖

```text
客户端 / 用户
   │
   ▼
[ subconverter-guard :8080 ]  (Rust 单二进制，内嵌 Vue 3 管理端)
   ├─ 真实 IP 解析（支持可信代理与 CIDR）
   ├─ 订阅地址 / 域名 / 订阅 ID 提取（线性正则，无 ReDoS 风险）
   ├─ 黑名单拦截 & 滑窗限流（IP / CIDR / 域名 / URL / 订阅 ID / UA）
   ├─ 审计日志写入 bundled SQLite（WAL 模式）+ SSE 实时推送
   ├─ 独立鉴权 WebUI（/admin/，由 rust-embed 直接内嵌）
   └─ 屏蔽公网直连 /readconf /updateconf /refreshrules /flushcache
   │
   ▼
[ tindy2013/subconverter :25500 ]（仅内网可达）
```

## 核心功能

- **请求监控与审计**
  - 记录真实客户端 IP、User-Agent、目标格式（`target`）、远程配置（`config`）、响应状态码、耗时与体积
  - 自动解码并按 `|` 拆分多条上游订阅地址（`url`），提取订阅域名
  - 自动提取订阅 ID / Token（支持配置参数名与自定义正则，兼容 `/getprofile?name=`）
  - 自动解析上游 `Subscription-Userinfo` 响应头（上传/下载/总量/到期时间）
  - 支持 SSE 实时日志推送、多条件检索、详情抽屉查看及 CSV/JSON 导出
- **黑名单与风控引擎**
  - 支持 6 类规则：**IP、CIDR 网段、域名（含子域）、订阅 URL、订阅 ID、User-Agent**
  - 支持永久或临时封禁（到期自动清理），规则变更即时生效
  - 日志列表 / 详情 / 概览排行均支持一键拉黑
  - 内置滑动窗口频率限制（`429`）与可选超限自动封禁
- **后端运维与安全隔离**
  - 探活上游 `/version` 版本与延迟
  - 在后台按钮触发 `readconf` / `refreshrules` / `flushcache`，`UPSTREAM_TOKEN` 仅保留在服务端
  - 拦截公网直接访问原版管理路由

## 本地构建与运行

确保已安装 **Bun**（构建前端）与 **Rust / Cargo**（构建并内嵌后端）：

```bash
# 1. 安装前端依赖并构建 dist/web
bun install
bun run build:web

# 2. 编译 Rust 后端（会自动将 dist/web 内嵌进单个二进制）
cargo build --release

# 3. 启动服务
cp .env.example .env
# 编辑环境变量（设置 UPSTREAM_URL / ADMIN_TOKEN）
./target/release/subconverter-guard
```

开发调试时（两个终端分别启动前端和后端）：
- `bun run dev:web` 启动 Vite 前端热更新（`http://localhost:5173/admin/`，自动代理 `/api` 与 `/sub` 到 `127.0.0.1:8080`）
- `DEV_FRONTEND_URL=http://127.0.0.1:5173 cargo run`（或写入 `.env` 后 `bun run dev:server`）启动 Rust 后端；设置 `DEV_FRONTEND_URL` 后访问 `http://localhost:8080/admin` 会自动 302 到 Vite 开发服务器，留空则继续使用内嵌的 `dist/web`
- `bun run typecheck` 检查 Vue 3 TypeScript 类型
- `cargo test` 运行全部单元测试与集成测试

## Docker Compose 部署

```bash
cp .env.example .env
# 编辑 .env 设置强密码 ADMIN_TOKEN
docker compose up -d --build
```

部署后：
- 订阅转换入口：`http://<your-host>:8080/sub?target=clash&url=...`
- 监控管理后台：`http://<your-host>:8080/admin/`

## 安全建议

- 务必设置强密码 `ADMIN_TOKEN`，生产环境建议放在 HTTPS 反向代理后面。
- 前面有 Nginx / Cloudflare / Caddy 时，设置 `TRUST_PROXY=true` 并准确配置 `TRUSTED_PROXIES`，避免伪造 `X-Forwarded-For`。
- 确保 `subconverter` 的 `25500` 端口仅监听内网/本机，防止绕过网关。
- 日志会记录明文订阅地址，请根据需要合理设置 `LOG_RETENTION_DAYS` 日志保留天数。
