# GitHub Star 验证与订阅地址保护

Subgate 默认在管理端对订阅地址进行**保留域名打码**（数据库始终通过 `db.key` + AES-256-GCM 完整加密保存）。关闭脱敏查看完整明文前，必须先完成 GitHub Star 验证。公开页底部同时常驻「安全与使用须知」入口，提示访客仅使用可信实例。

## 1. 工作机制（零配置）

采用 GitHub **OAuth Device Flow**（零 scope、无需 client secret 与回调地址），项目内置仓库地址与公开 `PROJECT_CLIENT_ID`，自托管开箱即用。

- 覆盖优先级：**后台设置**（`starGate.clientId` / `starGate.repo`） → **环境变量**（`GITHUB_CLIENT_ID` / `GITHUB_REPOSITORY`） → **项目内置**。
- 交互流程：在「系统 → 安全与维护 → GitHub Star」（或侧栏「版本信息」弹窗）发起验证 → GitHub 输入设备码授权 → 自动轮询校验 Star 状态。

## 2. 加密与脱敏规则

生效公式：`实际脱敏 = maskSubscriptionUrls || !isStarVerified`

- 默认 `maskSubscriptionUrls = true`，关闭开关（`PUT /api/admin/subscription-url-mask` 或 `PUT /api/admin/settings`）未完成 Star 验证直接返回 **403**；解除验证或取消 Star 后立即恢复打码。
- 打码覆盖范围：概览排行 `topSubIds`、订阅统计、请求日志（含实时 SSE 与 `matchedRuleValue`）、短链目标、聚合源地址、`url`/`sub_id` 黑名单（含配置导出）。保留协议、域名与无害参数名，敏感路径与参数值替换为 `•••`。
- 落库加密：首次启动在数据库同目录生成 `db.key`（`0600`），AES-256-GCM 密文格式 `enc:v1:<nonce>:<ciphertext>`；密钥损坏或不可读写时拒绝启动。**迁移备份必须同时保留 `db.key`**。
- 检索变化：日志 URL 搜索改为完整地址精确匹配（哈希索引），关键词搜索不再扫描加密 URL 字段。

## 3. 会话持久化与复核

- 验证结果与加密后的 GitHub token 存于 SQLite `star_sessions` 表，独立 Cookie `sg_star`（`HttpOnly`、`SameSite=Strict`，有效期 1 年）仅作索引。
- 重启、清 Cookie 或换浏览器后登录后台自动从数据库恢复，仅保留最近一次验证；「解除验证」会彻底删除记录。
- 距上次校验超过 24 小时时后台异步单飞复核：仅 `401` 判定失效并清除会话，`403`/`429` 按限流保留会话并退避 15 分钟。

## 4. 常见排障

| 现象 | 原因与处理 |
| --- | --- |
| 提示未内置 Client ID | 该构建未填 `PROJECT_CLIENT_ID`，请设置 `GITHUB_CLIENT_ID` |
| 未返回有效设备码 | Client ID 错误或 OAuth App 未开启 Device Flow |
| 仓库不存在或不可访问 | 仓库为私有、拼写错误或触发 GitHub API 限流 |
| 重启后变为未验证 | 记录已过期、执行过解除验证或 `db.key` 丢失，重新验证即可 |
