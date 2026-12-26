# GitHub Star 验证

Subgate 可以要求使用者先证明「已为项目点亮 Star」再使用受保护能力。这一层能力默认只提供**验证与门禁**，不限制任何现有功能：`protectedFeatures` 为空时，所有接口的行为与引入前完全一致。

## 目标与边界

- 提供可复用的「Star 已验证」判定，供后续按功能启用（例如订阅审计）。
- 仓库 owner（作者）自动豁免：owner 从 GitHub 仓库接口动态解析，不写死任何人。
- 不引入第三方依赖或托管服务，只与 GitHub 官方接口通信。
- 不在数据库、日志或前端保存 GitHub 访问令牌。

## 实现方式

采用 GitHub **OAuth Device Flow**：自托管场景不需要 client secret，也不需要回调地址，client ID 是公开值。授权时不申请任何 scope（零 scope）。

| 用途 | 端点 | 说明 |
| --- | --- | --- |
| 申请设备码 | `POST https://github.com/login/device/code` | 表单 `client_id`；返回 `device_code`、`user_code`、`verification_uri`、`expires_in`、`interval` |
| 换取令牌 | `POST https://github.com/login/oauth/access_token` | `grant_type=urn:ietf:params:oauth:grant-type:device_code`；轮询直到 `authorization_pending` 结束 |
| 读取身份 | `GET https://api.github.com/user` | 登录名与头像 |
| 解析 owner | `GET https://api.github.com/repos/{owner}/{repo}` | 取 `owner.login`，用于作者豁免 |
| 校验 Star | `GET https://api.github.com/user/starred/{owner}/{repo}` | `204` 已 Star，`404` 未 Star |

社区实现参考：`staron`（[npm](https://www.npmjs.com/package/staron)、[crates.io](https://crates.io/crates/staron)）同样使用 Device Flow，但定位是 CLI 与前端框架中间件（阻塞进程、终端提示、本地文件缓存），与 Subgate 自建的 axum 后端、后台登录态与设置持久化模型不匹配，因此本项目按上述端点直接实现，不引入该依赖。

## 配置（项目内置，部署者无需配置）

Star 验证验证的是**项目本身**：仓库和 OAuth App 都属于项目，由项目维护者一次性准备好，自托管实例开箱即用。

| 来源 | 值从哪里来 | 说明 |
| --- | --- | --- |
| 项目仓库 | Cargo `repository` 字段（构建期 `CARGO_PKG_REPOSITORY`） | 自动解析为 `owner/repo`，部署者不需要填写 |
| OAuth App Client ID | `server/star_gate.rs` 的 `PROJECT_CLIENT_ID` 常量 | 维护者在 GitHub 为仓库创建一次 OAuth App 并勾选 **Enable Device Flow** 后填入；公开值，无需 client secret |
| 覆盖值 | 后台设置 `starGate.clientId` / `starGate.repo` | 仅用于自建分支或私有部署，留空表示使用项目内置值 |
| 环境变量 | `GITHUB_CLIENT_ID` / `GITHUB_REPOSITORY` | 覆盖值的环境级等价物，便于容器编排 |

解析顺序：**后台覆盖 → 环境变量 → 项目内置**。后台「Star 验证」页会直接显示当前生效的仓库、Client ID 及各自来源（项目内置 / 环境变量 / 后台覆盖），不需要用户先做配置。

设置字段（随 SQLite 持久化）：

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `enabled` | `false` | 是否启用 Star 验证；关闭时不校验任何功能 |
| `maskSubscriptionUrls` | `false` | 是否在启用 Star 验证且未通过验证时隐藏订阅地址；默认关闭，与落库加密和演示脱敏模式解耦 |
| `clientId` | 空 | 可选覆盖，留空使用项目内置 Client ID |
| `repo` | 空 | 可选覆盖，留空使用项目内置仓库 |
| `protectedFeatures` | 空 | 受保护的功能标识（小写 kebab-case，最多 32 项）；为空表示不限制任何功能 |

启用校验：`enabled = true` 时项目仓库总能确定；只有 Client ID 在项目内置、环境变量与覆盖值都没有时保存返回 400，提示补上维护者常量或设置 `GITHUB_CLIENT_ID`。

### 维护者的一次性准备

1. 在 GitHub（Settings → Developer settings → OAuth Apps）为仓库创建 OAuth App，勾选 **Enable Device Flow**；不需要 client secret，也不需要回调地址。
2. 把公开的 Client ID 填到 `server/star_gate.rs` 的 `PROJECT_CLIENT_ID`，随代码发布。
3. 之后所有自托管实例点击「开始 GitHub 验证」即可，无需任何本地配置。

## 使用流程

1. 打开后台「系统 → Star 验证」（或侧栏底部「版本信息」弹窗里的验证入口），页面直接显示当前生效的项目仓库与 OAuth App 来源。
2. 点击「开始 GitHub 验证」，页面显示设备验证码与验证地址；在 GitHub 输入验证码并授权。若授权成功但尚未点亮 Star，弹窗会保持打开并提供「去仓库点亮 Star」与「我已点亮，重新检查」。
3. 页面按 GitHub 返回的 `interval` 轮询（遵循 `slow_down` 动态降频，标签页切到后台时自动暂停），成功后显示登录名、头像与状态：仓库作者显示「仓库作者自动豁免」，普通账号显示「已 Star」或「尚未 Star」。
4. 可随时「刷新状态」重新校验，或「解除验证」删除数据库中的验证记录（重启或换浏览器后也不会恢复）。

## 数据与安全

- **验证状态以数据库为准（实例级绑定 + Cookie 索引）**：验证结果与 GitHub access token 都保存在 SQLite 的 `star_sessions` 表；令牌使用 AES-256-GCM 加密（密钥为数据库同目录的 `db.key`），不写日志、不返回前端。浏览器 Cookie `sg_star`（`HttpOnly`、`SameSite=Strict`，反向代理透传 HTTPS 时附加 `Secure`，有效期一年）只是索引，与后台登录会话相互独立。
- **重启、换浏览器自动恢复**：只要数据库与 `db.key` 一起保留，进程重启、清空 Cookie、更换浏览器或访问地址变化后，后台登录成功即用数据库里最近一次验证恢复状态并补发 Cookie，不需要重新走 GitHub 授权；`db.key` 丢失或损坏时进程会拒绝静默回退到弱密钥。
- **只保留最近一次验证**：新的验证会替换旧记录；「解除验证」会同时删除数据库记录与恢复标识，重启后也不会重新出现。
- **后台异步每日复核（单飞 + 限流保护）**：距上次复核超过 24 小时时，访问状态接口会立即返回缓存结果并在后台异步单飞复核（不阻塞首屏）。更新状态时只更新状态列与时间戳，不重加密令牌；仅 `401` 认定授权失效并删除会话，`403`/`429` 按限流临时错误保留会话并退避 15 分钟。
- **作者豁免来自 GitHub**：owner 只从 `GET /repos/{owner}/{repo}` 读取，绝不根据登录用户名推断，避免任意账号自我豁免。
- **失败不降级**：GitHub API 不可达或仓库不可公开读取时返回明确错误，不会把账号当作已验证。
- **不申请 scope**：零 scope 只能读取公开身份与 star 状态，不能访问私有仓库或修改任何 GitHub 数据。

## 订阅地址加密与隐私脱敏（与 Star 验证解耦）

数据库落库加密（`db.key` + AES-256-GCM）**始终默认开启**，不依赖是否启用 Star 验证。管理端是否显示订阅地址明文由以下优先级决定：

1. **演示/隐私脱敏模式**（顶栏「脱敏」按钮 / `PUT /api/admin/privacy-mask`）：开启后即使已 Star 也隐藏订阅地址，方便截图与演示；
2. **Star 门禁隐藏**（需同时开启 `starGate.enabled` 与 `starGate.maskSubscriptionUrls`，后者默认 `false`）：未验证时隐藏；
3. **默认明文可见**。

| 数据 | 存储 | 脱敏时 | 正常时 |
| --- | --- | --- | --- |
| 请求日志的请求地址、查询串、配置地址、订阅链接、最终地址（含 SSE 实时流） | 密文 | 占位地址 `https://hidden.invalid/star-required`，查询串与订阅链接清空 | 正常显示 |
| 短链目标地址（列表、创建、更新） | 密文 | 占位地址 | 正常显示 |
| 聚合源地址（列表、创建、更新、刷新） | 密文 | 占位地址（编辑留空或提交占位符保留原链接） | 正常显示 |
| 黑名单 `url` 类型规则（列表、写接口与配置导出） | 明文 | 占位地址 | 正常显示 |
| 订阅域名、订阅 ID、请求路径 | 明文 | 正常显示（用于统计与筛选） | 正常显示 |

存储层使用 AES-256-GCM：密钥在首次启动时生成于数据库同目录的 `db.key`（Unix 权限 0600），密文格式 `enc:v1:<nonce>:<ciphertext>`。旧版本的明文记录在启动时自动迁移为密文。密钥文件损坏或无权读取时启动将直接报错拒绝回退到全零密钥。

> `db.key` 必须与数据库一起备份（JSON 配置导出不包含 `db.key`）；密钥文件丢失后，上述加密字段将无法恢复。

加密带来的检索变化：

- 日志的 URL 片段搜索不再可用，改为**完整地址的精确匹配**（服务端保存哈希列）。
- 关键词搜索不再扫描请求地址、查询串与订阅链接，其余可见字段不受影响。
- 订阅统计仍按域名与订阅 ID 聚合，不受影响。

## 门禁接入

受保护功能在进入业务逻辑前调用 `star_gate::require_starred`：

```rust
if let Some(response) = crate::star_gate::require_starred(&state, &headers, "subscription-audit").await {
    return response; // 403：该功能需要先完成 GitHub Star 验证
}
```

判定规则：`enabled = false` 或功能不在 `protectedFeatures` 中时直接放行；否则要求当前会话存在未过期的验证结果，且「已 Star」或「作者豁免」之一成立。当前阶段没有任何调用点，因此不拦截任何操作。

## 排障

| 现象 | 可能原因 |
| --- | --- |
| 保存提示项目未内置 Client ID | 该构建的 `PROJECT_CLIENT_ID` 为空，且未设置 `GITHUB_CLIENT_ID` |
| 「开始 GitHub 验证」不可用 | 存在未保存的草稿，或当前构建缺少 Client ID |
| 提示 GitHub 未返回有效的设备码 | Client ID 错误，或该 OAuth App 未启用 Device Flow |
| 提示仓库不存在或不可公开访问 | 仓库为私有、地址拼写错误，或 GitHub API 限流 |
| 刷新状态提示授权已失效 | 用户在 GitHub 侧撤销了授权，需要重新验证 |
| 重启或换浏览器后显示未验证 | 数据库中没有有效记录（已过期或执行过「解除验证」），或 `db.key` 丢失导致令牌无法解密；重新验证一次即可 |
