# 安全策略

## 支持的版本

项目按日期版本发布，仅在**最新版本**修复安全问题，旧版本请先升级。

## 报告漏洞

**切勿通过公开 Issue、PR 或 Discussions 披露可利用漏洞或任何敏感信息。**

请通过仓库 **Security → Report a vulnerability**（GitHub Security Advisories）私密提交，或发送邮件至 **geekMus@qq.com**（标题注明 `[Security] Subgate`）。报告请包含受影响版本、部署方式、复现步骤与影响范围，切勿附带真实数据库或有效凭据。

## 范围

- **范围内**：双端口隔离绕过、后台认证/会话/TOTP 绕过、黑名单/限流/IP 识别绕过、SSRF 绕过、敏感信息泄露、XSS、托管转换器/Docker API 滥用、高危依赖漏洞。
- **范围外**：上游 `subconverter` 或社区镜像自身漏洞、未按 [docs/DEPLOY.md](docs/DEPLOY.md) 暴露管理口/Docker socket 或使用弱密码导致的部署风险。

## 安全约定

- **认证与会话**：密码使用 Argon2 加盐哈希（数据库密码优先于 `ADMIN_PASSWORD`）；支持可选 TOTP 两步验证（防同一时间步重放，开启后自动禁止密码 Bearer 鉴权）；会话 Cookie 为 `HttpOnly`、`SameSite=Strict`，认证失败共用每 IP 5 次/分钟限速。
- **双端口隔离**：公网口仅暴露公开转换接口与公开页；管理页面、`/api/admin/*`、`/metrics` 与 `/readconf` 等管理路径在公网口返回 404/403。
- **落库加密**：订阅链接、短链目标、聚合源与 Star 会话通过数据库同目录 `db.key`（`0600`）以 AES-256-GCM 加密保存；后端 Token 与 TOTP 密钥优先使用 `SUBGATE_SECRET_KEY` 加密（未配置时由 `db.key` 兜底）；日志不保存节点内容与完整响应。
- **可信代理**：仅当直连来源命中可信代理列表（默认 `127.0.0.1,::1`）时才采信转发头。
- **出站 SSRF 防护**：原订阅、聚合源、Webhook 与规则抓取统一走 `OutboundClient`，校协议并固定 DNS 解析，重定向逐跳校验（最多 5 跳），默认拒绝回环、私网、CGNAT、链路本地、保留段与云元数据地址（允许域名解析出的代理 Fake-IP `198.18.0.0/15` / `fdfe:dcba:9876::/48`，但拒绝 URL 字面量填写）。仅 `SSRF_ALLOW_PRIVATE_NETWORKS=true` 放行回环/私网（元数据与链路本地始终禁止）。
- **Docker 权限**：挂载 `docker.sock` 等同宿主机 root 权限，仅限可信环境使用，严禁将 Docker API 或代理端口暴露到公网。
