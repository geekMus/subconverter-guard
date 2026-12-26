import { t } from "@shared/i18n";
import type {
  RuleEntrySpec,
  RuleGroupSpec,
  RulePostprocessProfile,
  RuleSpec,
} from "@shared/types";

export interface RuleDraftSnapshot {
  name: string;
  description: string;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
}

export interface RuleTemplatePack {
  id: string;
  labelKey: string;
  descriptionKey: string;
  defaultTargetHint: "proxy" | "direct" | "reject";
  rules: string[];
}

export interface ParsedBulkResult {
  entries: RuleEntrySpec[];
  skipped: number;
}

export type RuleDiffRevertTarget =
  | { type: "name" }
  | { type: "entry"; entryId: string }
  | { type: "entryOrder" }
  | { type: "group"; groupName: string }
  | { type: "groupOrder" }
  | { type: "extraRules" }
  | { type: "profile" };

export interface RuleDiffItem {
  kind: "added" | "removed" | "modified";
  section: "entry" | "group" | "policy";
  label: string;
  detail?: string;
  revertTarget: RuleDiffRevertTarget;
}

export interface RuleDiffSummary {
  items: RuleDiffItem[];
  addedCount: number;
  removedCount: number;
  modifiedCount: number;
}

export interface RuleForkPayload {
  kind: "rule" | "builtin" | "remote" | "manual";
  ruleId?: string;
  builtinId?: string;
  url?: string;
  content?: string;
  name?: string;
}

export const RULE_TYPE_OPTIONS = [
  { value: "DOMAIN-SUFFIX", label: "DOMAIN-SUFFIX" },
  { value: "DOMAIN", label: "DOMAIN" },
  { value: "DOMAIN-KEYWORD", label: "DOMAIN-KEYWORD" },
  { value: "IP-CIDR", label: "IP-CIDR" },
  { value: "IP-CIDR6", label: "IP-CIDR6" },
  { value: "GEOIP", label: "GEOIP" },
  { value: "DST-PORT", label: "DST-PORT" },
  { value: "PROCESS-NAME", label: "PROCESS-NAME" },
  { value: "FINAL", label: "FINAL" },
];

export const GROUP_KIND_OPTIONS = [
  { value: "select", label: "select" },
  { value: "url-test", label: "url-test" },
  { value: "fallback", label: "fallback" },
  { value: "load-balance", label: "load-balance" },
];

export const BUILTIN_GROUP_TARGETS = ["DIRECT", "REJECT", "PASS"];

export const RULE_TEMPLATE_PACKS: RuleTemplatePack[] = [
  {
    id: "ai",
    labelKey: "template_ai_label",
    descriptionKey: "template_ai_desc",
    defaultTargetHint: "proxy",
    rules: [
      "DOMAIN-SUFFIX,openai.com",
      "DOMAIN-SUFFIX,chatgpt.com",
      "DOMAIN-SUFFIX,oaistatic.com",
      "DOMAIN-SUFFIX,anthropic.com",
      "DOMAIN-SUFFIX,claude.ai",
      "DOMAIN-SUFFIX,gemini.google.com",
      "DOMAIN-SUFFIX,perplexity.ai",
    ],
  },
  {
    id: "telegram",
    labelKey: "template_tg_label",
    descriptionKey: "template_tg_desc",
    defaultTargetHint: "proxy",
    rules: [
      "DOMAIN-SUFFIX,t.me",
      "DOMAIN-SUFFIX,telegram.org",
      "DOMAIN-SUFFIX,tdesktop.com",
      "DOMAIN-SUFFIX,telegra.ph",
      "IP-CIDR,91.108.4.0/22,no-resolve",
      "IP-CIDR,91.108.56.0/22,no-resolve",
      "IP-CIDR,149.154.160.0/20,no-resolve",
    ],
  },
  {
    id: "streaming",
    labelKey: "template_stream_label",
    descriptionKey: "template_stream_desc",
    defaultTargetHint: "proxy",
    rules: [
      "DOMAIN-SUFFIX,youtube.com",
      "DOMAIN-SUFFIX,googlevideo.com",
      "DOMAIN-SUFFIX,netflix.com",
      "DOMAIN-SUFFIX,nflxvideo.net",
      "DOMAIN-SUFFIX,spotify.com",
      "DOMAIN-SUFFIX,disneyplus.com",
    ],
  },
  {
    id: "lan",
    labelKey: "template_lan_label",
    descriptionKey: "template_lan_desc",
    defaultTargetHint: "direct",
    rules: [
      "DOMAIN-SUFFIX,local",
      "DOMAIN-SUFFIX,lan",
      "IP-CIDR,127.0.0.0/8,no-resolve",
      "IP-CIDR,10.0.0.0/8,no-resolve",
      "IP-CIDR,172.16.0.0/12,no-resolve",
      "IP-CIDR,192.168.0.0/16,no-resolve",
    ],
  },
  {
    id: "adblock",
    labelKey: "template_ad_label",
    descriptionKey: "template_ad_desc",
    defaultTargetHint: "reject",
    rules: [
      "DOMAIN-SUFFIX,doubleclick.net",
      "DOMAIN-SUFFIX,googlesyndication.com",
      "DOMAIN-SUFFIX,googleadservices.com",
      "DOMAIN-SUFFIX,adnxs.com",
    ],
  },
];

export function templatePackLabel(pack: RuleTemplatePack): string {
  switch (pack.id) {
    case "ai":
      return t("AI 服务");
    case "telegram":
      return t("Telegram 即时通讯");
    case "streaming":
      return t("常用流媒体");
    case "lan":
      return t("局域网与保留地址直连");
    case "adblock":
      return t("常见广告拦截");
    default:
      return pack.id;
  }
}

export function templatePackDesc(pack: RuleTemplatePack): string {
  switch (pack.id) {
    case "ai":
      return t("OpenAI、Claude、Gemini、Perplexity 等常用 AI 域名");
    case "telegram":
      return t("Telegram 官方域名与常用 IP 段");
    case "streaming":
      return t("YouTube、Netflix、Spotify、Disney+ 核心域名");
    case "lan":
      return t("常见内网网段与本地域名直连");
    case "adblock":
      return t("常见广告追踪域名拦截示例");
    default:
      return "";
  }
}

export function cloneData<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export function isFinalEntry(entry: Pick<RuleEntrySpec, "value" | "kind">): boolean {
  if (entry.kind === "url") return false;
  const trimmed = entry.value.trim().replace(/^\[\]/, "");
  return /^(FINAL|MATCH)(?:\s|,|$)/i.test(trimmed);
}

export function createEntryId(prefix = "custom"): string {
  const rand = Math.random().toString(36).slice(2, 7);
  return `${prefix}-${Date.now().toString(36)}-${rand}`;
}

export function createEmptyEntry(kind: "inline" | "url", target: string): RuleEntrySpec {
  return {
    id: createEntryId(kind === "url" ? "rs" : "rule"),
    target: target || "DIRECT",
    value: "",
    kind,
    enabled: true,
  };
}

export function createEmptyGroup(name = ""): RuleGroupSpec {
  return {
    name,
    kind: "select",
    members: [],
    testUrl: "",
    interval: null,
    timeout: null,
    tolerance: null,
    raw: "",
  };
}

export function insertEntriesBeforeFinal(
  entries: RuleEntrySpec[],
  incoming: RuleEntrySpec[],
): number {
  const finalIndex = entries.findIndex((item) => isFinalEntry(item));
  const at = finalIndex >= 0 ? finalIndex : entries.length;
  entries.splice(at, 0, ...incoming);
  return at;
}

export function parseBulkRuleText(
  raw: string,
  defaultTarget: string,
  existingEntries: RuleEntrySpec[],
): ParsedBulkResult {
  const seen = new Set(
    existingEntries.map((item) => `${item.kind}|${item.target.trim()}|${item.value.trim()}`),
  );
  const out: RuleEntrySpec[] = [];
  let skipped = 0;

  for (const rawLine of raw.split(/\r?\n/)) {
    let line = rawLine.trim();
    if (!line || line.startsWith("#") || line.startsWith(";")) continue;

    // Handle subconverter ruleset=TARGET,VALUE
    if (/^ruleset\s*=/i.test(line)) {
      const rest = line.slice(line.indexOf("=") + 1).trim();
      const comma = rest.indexOf(",");
      if (comma <= 0) {
        skipped += 1;
        continue;
      }
      const target = rest.slice(0, comma).trim() || defaultTarget;
      const value = rest.slice(comma + 1).trim();
      const kind: "url" | "inline" = /^https?:\/\//i.test(value) ? "url" : "inline";
      const cleanVal = kind === "inline" ? value.replace(/^\[\]/, "") : value;
      if (!cleanVal) {
        skipped += 1;
        continue;
      }
      const key = `${kind}|${target}|${cleanVal}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId(kind === "url" ? "rs" : "rule"), target, value: cleanVal, kind, enabled: true });
      continue;
    }

    // Handle bare URL as ruleset
    if (/^https?:\/\//i.test(line)) {
      const key = `url|${defaultTarget}|${line}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rs"), target: defaultTarget, value: line, kind: "url", enabled: true });
      continue;
    }

    // Handle Clash/inline rule like DOMAIN-SUFFIX,example.com[,TARGET][,no-resolve]
    line = line.replace(/^\-\s*/, "").replace(/^\[\]/, "").trim();
    const parts = line.split(",").map((p) => p.trim()).filter(Boolean);
    if (parts.length >= 2) {
      const ruleType = (parts[0] ?? "").toUpperCase();
      let target = defaultTarget;
      let value = line;
      if (ruleType === "FINAL" || ruleType === "MATCH") {
        target = parts[1] || defaultTarget;
        value = ruleType;
      } else if (parts.length >= 3) {
        const last = parts[parts.length - 1] ?? "";
        if (last.toLowerCase() === "no-resolve") {
          if (parts.length >= 4) {
            target = parts[parts.length - 2] ?? defaultTarget;
            value = [...parts.slice(0, parts.length - 2), last].join(",");
          }
        } else {
          target = last || defaultTarget;
          value = parts.slice(0, parts.length - 1).join(",");
        }
      }
      const key = `inline|${target}|${value}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rule"), target, value, kind: "inline", enabled: true });
      continue;
    }

    // Bare CIDR -> IP-CIDR
    if (/^\d{1,3}(?:\.\d{1,3}){3}\/\d{1,2}$/.test(line)) {
      const value = `IP-CIDR,${line},no-resolve`;
      const key = `inline|${defaultTarget}|${value}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rule"), target: defaultTarget, value, kind: "inline", enabled: true });
      continue;
    }

    // Bare domain -> DOMAIN-SUFFIX
    if (/^[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+$/.test(line)) {
      const value = `DOMAIN-SUFFIX,${line}`;
      const key = `inline|${defaultTarget}|${value}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rule"), target: defaultTarget, value, kind: "inline", enabled: true });
      continue;
    }

    skipped += 1;
  }

  return { entries: out, skipped };
}

export function formatExtraRuleParts(rule: string): { value: string; target: string } {
  const parts = rule.split(",").map((p) => p.trim());
  if (parts.length < 3) return { value: rule.trim(), target: "" };
  const last = parts[parts.length - 1] ?? "";
  if (last.toLowerCase() === "no-resolve" && parts.length >= 4) {
    return {
      target: parts[parts.length - 2] ?? "",
      value: [...parts.slice(0, parts.length - 2), last].join(","),
    };
  }
  return {
    target: last,
    value: parts.slice(0, parts.length - 1).join(","),
  };
}

export function composeExtraRule(value: string, target: string): string {
  const v = value.trim();
  const tg = target.trim();
  if (!v) return "";
  if (!tg) return v;
  const parts = v.split(",").map((p) => p.trim()).filter(Boolean);
  if (parts.length >= 2 && parts[parts.length - 1]?.toLowerCase() === "no-resolve") {
    return [...parts.slice(0, parts.length - 1), tg, "no-resolve"].join(",");
  }
  return `${v},${tg}`;
}

export function suggestTemplateTarget(
  hint: "proxy" | "direct" | "reject",
  groups: RuleGroupSpec[],
): string {
  const names = groups.map((g) => g.name.trim()).filter(Boolean);
  if (hint === "direct") {
    return names.find((n) => /direct/i.test(n) || n.includes(t("直连"))) || "DIRECT";
  }
  if (hint === "reject") {
    return names.find((n) => /reject|adblock/i.test(n) || n.includes(t("广告")) || n.includes(t("拦截"))) || "REJECT";
  }
  return (
    names.find((n) => /proxy/i.test(n) || n.includes(t("代理")) || n.includes(t("节点选择"))) ||
    names[0] ||
    "DIRECT"
  );
}

export function formatRegionPreview(
  format: string,
  fallbackName: string,
  fallbackEnabled: boolean,
): string[] {
  const samples = [
    { flag: "🇭🇰", name: t("香港"), name_en: "Hong Kong", iso: "HK" },
    { flag: "🇯🇵", name: t("日本"), name_en: "Japan", iso: "JP" },
    { flag: "🇸🇬", name: t("新加坡"), name_en: "Singapore", iso: "SG" },
    { flag: "🇺🇸", name: t("美国"), name_en: "United States", iso: "US" },
  ];
  const template = format.trim() || "{flag} {name}";
  const list = samples.map((item) =>
    template
      .replaceAll("{flag}", item.flag)
      .replaceAll("{name}", item.name)
      .replaceAll("{name_en}", item.name_en)
      .replaceAll("{iso}", item.iso)
      .trim(),
  ).filter(Boolean);
  if (fallbackEnabled) {
    list.push(fallbackName.trim() || t("其他节点"));
  }
  return list;
}

function sameStringArray(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function sameGroup(a: RuleGroupSpec, b: RuleGroupSpec): boolean {
  return (
    a.name === b.name &&
    a.kind === b.kind &&
    a.testUrl === b.testUrl &&
    a.interval === b.interval &&
    a.timeout === b.timeout &&
    a.tolerance === b.tolerance &&
    a.raw === b.raw &&
    sameStringArray(a.members, b.members)
  );
}

export function serializeGroupRaw(group: RuleGroupSpec): string {
  const name = (group.name ?? "").trim();
  const kind = (group.kind ?? "").trim();
  if (!name || !kind) return "";
  if (kind.toLowerCase() === "select") {
    const members = (group.members ?? []).map((m) => m.trim()).filter(Boolean);
    return [name, "select", ...members].join("`");
  }
  const pattern = (group.members?.[0] ?? "").trim() || ".*";
  const testUrl = (group.testUrl ?? "").trim() || "http://www.gstatic.com/generate_204";
  const interval = group.interval != null && group.interval > 0 ? Math.round(group.interval) : 300;
  const timeout = group.timeout != null && group.timeout > 0 ? String(Math.round(group.timeout)) : "";
  const tolerance = group.tolerance != null && group.tolerance >= 0 ? String(Math.round(group.tolerance)) : "";
  const timing = tolerance !== "" ? `${interval},${timeout},${tolerance}` : timeout !== "" ? `${interval},${timeout}` : String(interval);
  return `${name}\`${kind}\`${pattern}\`${testUrl}\`${timing}`;
}

export function computeRuleDiff(
  base: RuleDraftSnapshot | null,
  current: RuleDraftSnapshot,
): RuleDiffSummary {
  const items: RuleDiffItem[] = [];
  if (!base) {
    return { items, addedCount: 0, removedCount: 0, modifiedCount: 0 };
  }

  if (base.name !== current.name) {
    items.push({
      kind: "modified",
      section: "policy",
      label: t("规则名称"),
      detail: `${base.name || "-"} → ${current.name || "-"}`,
      revertTarget: { type: "name" },
    });
  }

  const baseEntries = new Map(base.spec.entries.map((e) => [e.id, e]));
  const currEntries = new Map(current.spec.entries.map((e) => [e.id, e]));

  for (const entry of current.spec.entries) {
    const prev = baseEntries.get(entry.id);
    if (!prev) {
      items.push({
        kind: "added",
        section: "entry",
        label: entry.value || t("空规则"),
        detail: `→ ${entry.target}`,
        revertTarget: { type: "entry", entryId: entry.id },
      });
    } else if (
      prev.value !== entry.value ||
      prev.target !== entry.target ||
      prev.enabled !== entry.enabled ||
      prev.kind !== entry.kind
    ) {
      items.push({
        kind: "modified",
        section: "entry",
        label: entry.value || prev.value || t("空规则"),
        detail: `${prev.target} → ${entry.target}${prev.enabled !== entry.enabled ? (entry.enabled ? ` (${t("启用")})` : ` (${t("停用")})`) : ""}`,
        revertTarget: { type: "entry", entryId: entry.id },
      });
    }
  }
  for (const prev of base.spec.entries) {
    if (!currEntries.has(prev.id)) {
      items.push({
        kind: "removed",
        section: "entry",
        label: prev.value || t("空规则"),
        detail: `→ ${prev.target}`,
        revertTarget: { type: "entry", entryId: prev.id },
      });
    }
  }

  const baseOrder = base.spec.entries.filter((e) => currEntries.has(e.id)).map((e) => e.id);
  const currOrder = current.spec.entries.filter((e) => baseEntries.has(e.id)).map((e) => e.id);
  if (baseOrder.length > 1 && baseOrder.some((id, idx) => currOrder[idx] !== id)) {
    items.push({
      kind: "modified",
      section: "entry",
      label: t("规则顺序"),
      detail: t("已调整规则条目顺序"),
      revertTarget: { type: "entryOrder" },
    });
  }

  const baseGroups = new Map(base.spec.groups.map((g) => [g.name, g]));
  const currGroups = new Map(current.spec.groups.map((g) => [g.name, g]));

  for (const group of current.spec.groups) {
    const prev = baseGroups.get(group.name);
    if (!prev) {
      items.push({
        kind: "added",
        section: "group",
        label: group.name,
        detail: group.kind,
        revertTarget: { type: "group", groupName: group.name },
      });
    } else if (!sameGroup(prev, group)) {
      items.push({
        kind: "modified",
        section: "group",
        label: group.name,
        detail: `${prev.kind} → ${group.kind}`,
        revertTarget: { type: "group", groupName: group.name },
      });
    }
  }
  for (const prev of base.spec.groups) {
    if (!currGroups.has(prev.name)) {
      items.push({
        kind: "removed",
        section: "group",
        label: prev.name,
        detail: prev.kind,
        revertTarget: { type: "group", groupName: prev.name },
      });
    }
  }

  const baseGroupOrder = base.spec.groups.filter((g) => currGroups.has(g.name)).map((g) => g.name);
  const currGroupOrder = current.spec.groups.filter((g) => baseGroups.has(g.name)).map((g) => g.name);
  if (baseGroupOrder.length > 1 && baseGroupOrder.some((name, idx) => currGroupOrder[idx] !== name)) {
    items.push({
      kind: "modified",
      section: "group",
      label: t("策略组顺序"),
      detail: t("已调整策略组顺序"),
      revertTarget: { type: "groupOrder" },
    });
  }

  if (!sameStringArray(base.profile.extraRules, current.profile.extraRules)) {
    const baseExtra = base.profile.extraRules.length;
    const currExtra = current.profile.extraRules.length;
    items.push({
      kind: "modified",
      section: "policy",
      label: t("动态追加规则"),
      detail: `${baseExtra} → ${currExtra}`,
      revertTarget: { type: "extraRules" },
    });
  }

  const baseProfileRest = { ...base.profile, extraRules: [] };
  const currProfileRest = { ...current.profile, extraRules: [] };
  if (JSON.stringify(baseProfileRest) !== JSON.stringify(currProfileRest)) {
    items.push({
      kind: "modified",
      section: "policy",
      label: t("动态策略"),
      detail: t("已调整动态策略配置"),
      revertTarget: { type: "profile" },
    });
  }

  return {
    items,
    addedCount: items.filter((i) => i.kind === "added").length,
    removedCount: items.filter((i) => i.kind === "removed").length,
    modifiedCount: items.filter((i) => i.kind === "modified").length,
  };
}

export function renameGroupInSpec(
  spec: RuleSpec,
  oldName: string,
  newName: string,
): RuleSpec {
  const next = cloneData(spec);
  const from = oldName.trim();
  const to = newName.trim();
  if (!from || !to || from === to) return next;

  for (const group of next.groups) {
    if (group.name.trim() === from) {
      group.name = to;
    }
    group.members = group.members.map((member) => {
      const m = member.trim();
      if (m === `[]${from}`) return `[]${to}`;
      if (m === from) return to;
      return member;
    });
    if (group.raw) {
      const segs = group.raw.split("`");
      if (segs[0]?.trim() === from) segs[0] = to;
      group.raw = segs
        .map((seg, idx) => (idx >= 2 && seg.trim() === `[]${from}` ? `[]${to}` : seg))
        .join("`");
    } else {
      group.raw = serializeGroupRaw(group);
    }
  }
  for (const entry of next.entries) {
    if (entry.target.trim() === from) {
      entry.target = to;
    }
  }
  return next;
}
