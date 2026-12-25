// Star 验证（GitHub Device Flow）相关文案。
export const part26: Record<string, string> = {
  "Star 验证": "Star verification",
  "当前值来自环境变量 GITHUB_CLIENT_ID": "Using the GITHUB_CLIENT_ID environment variable",
  "当前值来自后台设置": "Using the value saved in the admin settings",
  "尚未配置 Client ID": "No Client ID configured",
  "当前值来自环境变量 GITHUB_REPOSITORY": "Using the GITHUB_REPOSITORY environment variable",
  "尚未配置仓库": "No repository configured",
  "仓库作者：{owner}": "Repository owner: {owner}",
  "已保存 Star 验证设置": "Star verification settings saved",
  "请在 GitHub 输入验证码 {code}": "Enter the code {code} on GitHub",
  "验证码已过期，请重新获取": "The device code expired; request a new one",
  "GitHub Star 验证已完成": "GitHub star verification completed",
  "验证状态已刷新": "Verification status refreshed",
  "已解除 Star 验证": "Star verification cleared",
  "验证码已复制": "Device code copied",
  "复制失败，请手动选择验证码": "Copy failed; select the code manually",
  "正在加载 Star 验证状态…": "Loading star verification status…",
  "加载 Star 验证状态失败：{reason}": "Failed to load star verification status: {reason}",
  "操作失败：{error}": "Action failed: {error}",
  "验证状态": "Verification status",
  "验证一次即可长期使用；Star 状态每天复核一次，取消 Star 后受保护功能会重新受限。":
    "Verify once and keep access; the star status is rechecked daily, and protected features are limited again if the star is removed.",
  "仓库作者自动豁免": "Repository owner exempt",
  "已 Star": "Starred",
  "尚未 Star": "Not starred yet",
  "验证有效期至 {time}": "Valid until {time}",
  "刷新状态": "Refresh status",
  "解除验证": "Clear verification",
  "尚未完成 GitHub Star 验证": "GitHub star verification not completed",
  "完成验证后可证明你已为项目点亮 Star；仓库作者由 GitHub 接口自动识别并豁免，无需 Star。":
    "Verifying proves you starred the project; the repository owner is detected from GitHub and exempted automatically.",
  "设备验证码": "Device code",
  "复制验证码": "Copy code",
  "打开 GitHub 验证页面": "Open GitHub verification page",
  "取消验证": "Cancel verification",
  "开始 GitHub 验证": "Verify with GitHub",
  "请先保存配置后再开始验证": "Save the configuration before starting verification",
  "请先填写并保存 Client ID 与项目仓库": "Fill in and save the Client ID and repository first",
  "验证配置": "Verification settings",
  "在 GitHub 创建 OAuth App 并勾选 Enable Device Flow；本项目不需要 client secret 与回调地址。":
    "Create a GitHub OAuth App with Enable Device Flow turned on; no client secret or callback URL is needed.",
  "启用 Star 验证": "Enable star verification",
  "开启后只有完成验证的账号才能使用受保护功能；当前受保护功能为空，不会限制任何现有功能。":
    "When enabled, only verified accounts can use protected features. No features are protected yet, so nothing is restricted.",
  "OAuth App Client ID": "OAuth App Client ID",
  "例如 Iv1.0123456789abcdef": "e.g. Iv1.0123456789abcdef",
  "项目仓库": "Project repository",
  "受保护功能": "Protected features",
  "受保护功能需要完成 Star 验证后才能使用，按功能标识登记。":
    "Protected features require star verification; register them by feature key.",
  "当前没有受 Star 验证限制的功能": "No features are protected by star verification yet",
  "后续可按需把订阅审计等能力加入保护列表；现在验证只用于确认身份，不会拦截任何操作。":
    "Later you can add capabilities such as subscription audit to the protected list; for now verification only confirms identity and blocks nothing.",
  "项目内置":
    "Built into the project",
  "后台覆盖":
    "Console override",
  "验证使用项目自带的 GitHub 仓库与 OAuth App，自托管无需配置；OAuth App 只需开启 Device Flow。":
    "Verification uses the project's own GitHub repository and OAuth App, so self-hosting needs no setup; the OAuth App only has to enable Device Flow.",
  "默认使用项目内置的仓库与 OAuth App，自托管无需配置；仅在自建分支或私有部署时才需要填写覆盖值。":
    "By default the built-in repository and OAuth App are used, so self-hosting needs no configuration; overrides are only for forks or private deployments.",
  "项目尚未内置 Client ID，可通过环境变量 GITHUB_CLIENT_ID 提供":
    "No Client ID is built into this build yet; provide one through the GITHUB_CLIENT_ID environment variable",
  "Client ID 覆盖值（可选）":
    "Client ID override (optional)",
  "仓库覆盖值（可选）":
    "Repository override (optional)",
  "留空则使用项目内置值":
    "Leave empty to use the built-in value",
  "开启后请求日志与短链中的订阅地址会隐藏为占位地址，完成验证后恢复显示；这些字段在数据库中始终是密文。":
    "When enabled, subscription addresses in request logs and short links are replaced by a placeholder until verification completes; these fields stay encrypted at rest.",
  "GitHub Star 验证":
    "GitHub star verification",
  "点击开始后，在 GitHub 输入页面给出的验证码即可完成授权。":
    "Start, then enter the code shown here on GitHub to finish authorizing.",
  "GitHub Star":
    "GitHub Star",
  "已验证":
    "Verified",
  "未验证":
    "Not verified",
  "重新验证":
    "Verify again",
  "验证":
    "Verify",
  "未能自动打开 GitHub，请点击下方按钮继续":
    "Could not open GitHub automatically; use the button below",
  "在 GitHub 输入下方验证码完成授权":
    "Enter the code below on GitHub to authorize",
  "正在获取验证码…":
    "Requesting a device code…",
};
