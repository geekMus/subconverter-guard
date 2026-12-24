import { t } from "@shared/i18n";
import type { EvidenceItem, RuleIssue } from "@shared/types";

export function ruleIssueText(issue: RuleIssue): string {
  const p = issue.params ?? {};
  switch (issue.code) {
    case "name.required":
      return t("请填写规则名称");
    case "name.tooLong":
      return t("规则名称不能超过 {max} 个字符", p);
    case "name.invalidChars":
      return t("规则名称不能包含控制字符");
    case "spec.invalid":
      return t("规则结构无效：{reason}", p);
    case "spec.tooManyEntries":
      return t("动态规则条目不能超过 {max} 条", p);
    case "spec.tooManyGroups":
      return t("动态规则策略组不能超过 {max} 个", p);
    case "spec.noEntries":
      return t("尚未配置任何规则条目");
    case "spec.noEnabledEntries":
      return t("没有启用的规则条目");
    case "spec.noFinal":
      return t("未检测到 FINAL / MATCH 兜底规则，未匹配流量可能走客户端默认策略");
    case "group.emptyName":
      return t("第 {index} 个策略组缺少名称", p);
    case "group.duplicate":
      return t("第 {index} 个策略组与已有分组重名：{name}", p);
    case "group.invalidKind":
      return t("策略组「{name}」的类型无效：{kind}", p);
    case "group.invalidDefinition":
      return t("策略组「{name}」的原始定义格式无效", p);
    case "group.unknownMember":
      return t("策略组「{group}」引用了未知成员：{member}", p);
    case "group.invalidRegex":
      return t("策略组「{group}」的正则表达式可能无效：{pattern}", p);
    case "entry.missingTarget":
      return t("第 {index} 条规则缺少目标分组", p);
    case "entry.unknownTarget":
      return p.rule
        ? t("第 {index} 条追加规则引用了未定义的目标分组「{target}」", p)
        : t("第 {index} 条规则引用了未定义的目标分组「{target}」", p);
    case "entry.missingValue":
      return t("第 {index} 条规则（目标：{target}）缺少匹配内容", p);
    case "entry.afterFinal":
      return t("第 {index} 条规则位于 FINAL / MATCH 之后，不会生效：{value}", p);
    case "entry.duplicate":
      return t("第 {index} 条规则与前面重复：{value} → {target}", p);
    case "entry.invalidUrl":
      return t("第 {index} 条规则集地址无效：{value}", p);
    case "entry.multipleFinal":
      return t("第 {index} 条规则是多余的 FINAL / MATCH（仅第一条生效）", p);
    case "rule.tooLong":
      return t("第 {index} 条内联规则超过 {max} 个字符", p);
    case "rule.unknownType":
      return t("第 {index} 条规则使用了未知规则类型：{type}", p);
    case "rule.missingPayload":
      return t("第 {index} 条规则缺少匹配内容（类型：{type}）", p);
    case "rule.invalidDomain":
      return t("第 {index} 条规则（{type}）中的域名格式无效：{domain}", p);
    case "rule.invalidKeyword":
      return t("第 {index} 条规则（{type}）中的关键词格式无效：{value}", p);
    case "rule.invalidCidr":
      return t("第 {index} 条规则中的 CIDR 网段无效：{value}", p);
    case "rule.invalidIp":
      return t("第 {index} 条规则中的 IP 地址无效：{value}", p);
    case "rule.invalidGeo":
      return t("第 {index} 条规则（{type}）中的地区代码无效：{value}", p);
    case "rule.invalidPort":
      return t("第 {index} 条规则中的端口格式无效：{value}", p);
    case "rule.invalidRegex":
      return t("第 {index} 条规则中的正则表达式可能无效：{value}", p);
    case "rule.invalidPayload":
      return t("第 {index} 条规则内容无效（{type}）：{value}", p);
    case "rule.invalidFinal":
      return t("第 {index} 条 FINAL / MATCH 规则不能包含额外内容：{value}", p);
    case "options.invalidClashRuleBase":
      return t("clash_rule_base 地址无效：{value}", p);
    case "extra.tooMany":
      return t("追加规则不能超过 {max} 条", p);
    case "extra.tooLong":
      return t("第 {index} 条追加规则过长", p);
    case "extra.invalidFormat":
      return t("第 {index} 条追加规则格式无效：{rule}", p);
    case "extra.invalidFinal":
      return t("追加规则不能使用 FINAL / MATCH：{rule}", p);
    case "extra.missingTarget":
      return t("第 {index} 条追加规则缺少目标分组：{rule}", p);
    case "profile.invalid":
      return t("动态策略配置无效：{reason}", p);
    default:
      return issue.code;
  }
}

export function ruleFieldLabel(field?: string): string {
  switch (field) {
    case "name":
      return t("规则名称");
    case "entries":
      return t("规则条目");
    case "extraRules":
      return t("追加规则");
    case "groups":
      return t("策略组");
    case "options":
      return t("规则选项");
    case "profile":
      return t("动态策略");
    default:
      return "";
  }
}

export function ruleStatusLabel(status: string): string {
  switch (status) {
    case "draft":
      return t("草稿");
    case "published":
      return t("已发布");
    default:
      return status;
  }
}

export function ruleSourceKindLabel(kind: string): string {
  switch (kind) {
    case "builtin":
      return t("内置规则");
    case "remote":
      return t("公开配置规则");
    case "manual":
      return t("手动内容");
    default:
      return kind;
  }
}

export function roleLabel(role: string): string {
  switch (role) {
    case "direct":
      return t("直连");
    case "proxy":
      return t("代理");
    case "reject":
      return t("拦截");
    case "none":
      return t("未设置");
    default:
      return t("未知");
  }
}

export function groupMemberLabel(member: string): string {
  const trimmed = member.trim();
  return trimmed.startsWith("[]") ? trimmed.slice(2).trim() : trimmed;
}

export function capabilityLabel(id: string): string {
  switch (id) {
    case "adblock":
      return t("去广告与拦截");
    case "streaming":
      return t("影音与流媒体");
    case "ai":
      return t("AI 服务");
    case "telegram":
      return t("即时通讯");
    case "microsoft":
      return t("微软服务");
    case "apple":
      return t("苹果服务");
    case "google":
      return t("谷歌服务");
    case "gaming":
      return t("游戏平台");
    case "music":
      return t("音乐服务");
    case "download":
      return t("下载加速");
    case "lan":
      return t("局域网与直连");
    case "cloudflare":
      return t("Cloudflare / CDN");
    case "china":
      return t("中国大陆分流");
    case "globalProxy":
      return t("海外代理");
    case "extraRules":
      return t("动态追加规则");
    default:
      return id;
  }
}

export function formatLabel(format: string): string {
  switch (format) {
    case "ini":
      return t("Subconverter INI");
    case "clashYaml":
      return t("Clash YAML");
    case "ruleList":
      return t("逐行规则");
    default:
      return format;
  }
}

export function dynamicFeatureLabel(feature: string): string {
  switch (feature) {
    case "regionGroups":
      return t("动态地区分组");
    case "selectorPolicy":
      return t("选择器策略");
    case "extraRules":
      return t("动态追加规则");
    case "aliases":
      return t("自定义识别词");
    default:
      return feature;
  }
}

export function evidenceText(item: EvidenceItem): string {
  switch (item.kind) {
    case "group":
      return `${t("策略组")} ${item.label}`;
    case "selector":
      return item.target
        ? `${t("选择器")} ${item.label} → ${item.target}`
        : `${t("选择器")} ${item.label}`;
    case "extra":
      return `${t("追加规则")} ${item.label}`;
    case "ruleset":
    case "inline":
      return item.target ? `${item.label} → ${item.target}` : item.label;
    default:
      return item.label || item.target;
  }
}
