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
  "已开启演示脱敏模式，订阅地址已隐藏":
    "Demo privacy masking enabled; subscription URLs are now hidden",
  "已关闭演示脱敏模式，订阅地址已恢复显示":
    "Demo privacy masking disabled; subscription URLs are visible again",
  "切换演示脱敏模式失败：{reason}":
    "Failed to toggle demo privacy masking: {reason}",
  "演示脱敏模式已开启（点击恢复明文）":
    "Demo privacy masking is on (click to reveal URLs)",
  "开启演示脱敏模式（隐藏订阅地址）":
    "Enable demo privacy masking (hide subscription URLs)",
  "关闭演示脱敏模式":
    "Disable demo privacy masking",
  "开启演示脱敏模式":
    "Enable demo privacy masking",
  "已脱敏":
    "Masked",
  "脱敏":
    "Mask",
  "订阅审计（规划中）":
    "Subscription audit (planned)",
  "周期性订阅使用趋势与异常访问分析导出。":
    "Periodic subscription usage trends and anomaly analysis exports.",
  "规则批量对比（规划中）":
    "Batch rule diff (planned)",
  "多条规则并行检验、版本差异与失效规则集巡检。":
    "Parallel rule inspection, version diffs and broken ruleset checks.",
  "已授权 GitHub 账号，请先为项目点亮 Star 后刷新":
    "GitHub account authorized; star the repository and refresh status",
  "如果实例无法直连 GitHub，可在网络设置中配置出站代理。":
    "If this instance cannot reach GitHub directly, configure an outbound proxy in Network Settings.",
  "配置出站代理":
    "Configure proxy",
  "去仓库点亮 Star":
    "Star on GitHub",
  "订阅地址的数据库加密（db.key + AES-256-GCM）始终默认开启，与是否启用 Star 验证无关；也可以直接用顶栏的「脱敏」按钮一键切换演示脱敏模式。":
    "At-rest database encryption (db.key + AES-256-GCM) is always enabled regardless of Star verification. You can also use the top-bar Mask button to toggle demo privacy masking at any time.",
  "未验证时隐藏订阅地址":
    "Hide subscription URLs until verified",
  "开启后，只有同时启用 Star 验证且未通过验证时，日志、短链、聚合源与 URL 黑名单才会隐藏为占位地址；默认关闭。":
    "When enabled alongside Star verification, logs, short links, aggregation sources and URL blacklist rules show a placeholder until verified. Off by default.",
  "点击移除":
    "Click to remove",
  "勾选后随设置保存；现阶段不会拦截任何公网订阅转换或现有后台接口。":
    "Saved with settings; currently no public conversion or existing admin API is blocked.",
  "已完成 GitHub 授权，但尚未检测到 Star。":
    "GitHub authorization succeeded, but no star was detected yet.",
  "仍未检测到 Star，请在仓库页面点击 Star 后再试。":
    "Still no star detected. Star the repository and check again.",
  "重新获取验证码":
    "Request a new code",
  "已完成授权：@{login}":
    "Authorized as @{login}",
  "我已点亮，重新检查":
    "I starred it, recheck",
  "更新说明":
    "Release notes",
  "完整说明":
    "Full notes",
  "上次核验：{time}":
    "Last checked: {time}",
  "去点 Star":
    "Star repo",
  "设置":
    "Settings",
  "点亮 Star":
    "Star on GitHub",
  "脱敏反馈问题":
    "Report issue",
  "使用 GitHub Device Flow 零权限验证":
    "Zero-scope verification via GitHub Device Flow",
  "当前已脱敏，留空则保留原订阅链接":
    "Masked right now; leave empty to keep the existing subscription URL",
  "当前处于脱敏状态，留空保存将保留原订阅地址；如需替换，请输入新的 http/https 链接。":
    "Privacy masking is active. Leave this empty to keep the stored URL, or enter a new http/https URL to replace it.",
  "切换演示脱敏模式":
    "Toggle privacy mask",
  "发起 Star 验证":
    "Start star verification",
  "完成 Star 验证":
    "Complete star verification",
  "复核 Star 状态":
    "Recheck star status",
  "解除 Star 验证":
    "Clear star verification",
  "注意：导出的 JSON 不包含数据库加密密钥 db.key；备份数据库文件时请一并备份同目录的 db.key，否则日志、短链与聚合源中的加密地址将无法恢复。":
    "Note: exported JSON does not include the db.key encryption key. Always back up db.key alongside the database file, or encrypted URLs in logs, short links and aggregation sources cannot be recovered.",
  "无法连接":
    "unable to connect",
  "已开启订阅地址脱敏":
    "Subscription URL masking enabled",
  "已关闭订阅地址脱敏，现在可查看完整地址":
    "Subscription URL masking disabled; full URLs are now visible",
  "修改订阅地址脱敏开关":
    "Update subscription URL masking",
  "订阅地址脱敏与 GitHub Star":
    "Subscription URL masking & GitHub Star",
  "默认强制对订阅统计、日志、短链、聚合源与 URL 黑名单保留域名打码；关闭脱敏须先完成 GitHub Star 验证。":
    "Subscription URLs in stats, logs, short links, aggregation sources and URL blacklist rules are masked by default (domains preserved). Closing masking requires GitHub Star verification.",
  "订阅地址脱敏":
    "Mask subscription URLs",
  "已开启脱敏":
    "Masking on",
  "已关闭脱敏":
    "Masking off",
  "当前尚未完成 Star 验证，系统已自动保持强制脱敏；完成验证后才会恢复为完整明文。":
    "GitHub Star verification is not completed, so mandatory masking stays active until verified.",
  "数据库始终通过 db.key（AES-256-GCM）加密存储完整订阅地址，统计、筛选与转换不受影响。":
    "Full subscription URLs are always stored encrypted with db.key (AES-256-GCM); stats, filters and conversion are unaffected.",
  "零 scope 授权，仅核验公开身份与是否已点亮 Star；仓库作者自动豁免。":
    "Zero-scope OAuth verifying only public identity and star status; repository owner is exempted automatically.",
  "当前已开启订阅地址脱敏（仅保留域名），可在「系统 → 安全与维护」关闭。":
    "Subscription URL masking is currently on (domains preserved); you can disable it under System → Security & Maintenance.",
  "订阅地址默认已打码（仅保留域名），完成 GitHub Star 验证后可关闭脱敏查看完整地址。":
    "Subscription URLs are masked by default (domains preserved). Verify your GitHub Star to disable masking and view full URLs.",
  "验证 Star 解锁":
    "Verify Star to unlock",
  "验证 Star 解锁完整地址":
    "Verify Star to view full URL",
  "操作失败":
    "Action failed",
  "订阅 ID 已脱敏，验证 Star 后可按 ID 筛选":
    "Subscription ID is masked; verify Star to filter by full ID",
  "解锁":
    "Unlock",
  "订阅地址与 ID 强制脱敏":
    "Mandatory masking for subscription URLs & IDs",
  "默认强制对订阅统计、概览排行、日志、短链、聚合源与黑名单中的订阅地址和订阅 ID 打码（保留域名）；关闭脱敏须先完成 GitHub Star 验证。":
    "Subscription URLs and IDs across stats, overview rankings, logs, short links, aggregation sources and blacklist rules are masked by default (domains preserved). Disabling requires GitHub Star verification.",
};
