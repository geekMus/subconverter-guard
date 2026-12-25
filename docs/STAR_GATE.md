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

## 配置

配置保存在运行设置的 `starGate` 字段，位于后台「系统 → Star 验证」：

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `enabled` | `false` | 是否启用 Star 验证；关闭时不校验任何功能 |
| `clientId` | 空 | GitHub OAuth App 的 Client ID（公开值，最长 64 字符） |
| `repo` | 空 | 项目仓库，格式 `owner/repo`；owner 由 GitHub 接口解析并豁免 |
| `protectedFeatures` | 空 | 受保护的功能标识（小写 kebab-case，最多 32 项）；为空表示不限制任何功能 |

启用校验：`enabled = true` 时必须能解析出 Client ID 与仓库（来自设置或环境变量），否则保存返回 400。

### 环境变量

| 变量 | 说明 |
| --- | --- |
| `GITHUB_CLIENT_ID` | 后台未填写 Client ID 时的回退值，同时作为首次启动的默认值 |
| `GITHUB_REPOSITORY` | 后台未填写仓库时的回退值，格式 `owner/repo` |

设置值优先于环境变量；后台状态页会标注当前值来源（设置 / 环境变量 / 未配置）。

## 使用流程

1. 在 GitHub 创建 OAuth App（Settings → Developer settings → OAuth Apps），勾选 **Enable Device Flow**，把 Client ID 填入后台；不需要生成 client secret，也不需要填写回调地址。
2. 在后台填写项目仓库 `owner/repo` 并保存。
3. 点击「开始 GitHub 验证」，页面显示设备验证码与验证地址；在 GitHub 输入验证码并授权。
4. 页面按 GitHub 返回的 `interval` 轮询，成功后显示登录名、头像与状态：仓库作者显示「仓库作者自动豁免」，普通账号显示「已 Star」或「尚未 Star」。
5. 可随时「刷新状态」重新校验，或「解除验证」清空当前会话的验证结果。

## 数据与安全

- **令牌只在内存**：GitHub access token 仅保存在进程内验证会话中，用于「刷新状态」，不写数据库、不写日志、不返回前端；进程重启即失效。
- **验证结果 24 小时**：验证会话保存在独立 Cookie（`sg_star`，`HttpOnly`、`SameSite=Strict`，反向代理透传 HTTPS 时附加 `Secure`），与后台登录会话相互独立，到期后需重新验证。
- **作者豁免来自 GitHub**：owner 只从 `GET /repos/{owner}/{repo}` 读取，绝不根据登录用户名推断，避免任意账号自我豁免。
- **失败不降级**：GitHub API 不可达或仓库不可公开读取时返回明确错误，不会把账号当作已验证。
- **不申请 scope**：零 scope 只能读取公开身份与 star 状态，不能访问私有仓库或修改任何 GitHub 数据。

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
| 保存提示需要填写 Client ID / 项目仓库 | `enabled = true` 但两项至少缺一，且环境变量也未提供 |
| 「开始 GitHub 验证」不可用 | 存在未保存的草稿，或 Client ID / 仓库尚未配置 |
| 提示 GitHub 未返回有效的设备码 | Client ID 错误，或该 OAuth App 未启用 Device Flow |
| 提示仓库不存在或不可公开访问 | 仓库为私有、地址拼写错误，或 GitHub API 限流 |
| 刷新状态提示授权已失效 | 用户在 GitHub 侧撤销了授权，需要重新验证 |
