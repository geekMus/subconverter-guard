<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleIssue,
  RuleProfileContent,
  RuleProvider,
  RuleTestResult,
  RuleValidation,
} from "@shared/types";
import {
  ArrowDown,
  ArrowUp,
  Check,
  CheckCircle2,
  ChevronRight,
  CircleAlert,
  ClipboardCopy,
  ClipboardPaste,
  Copy,
  Expand,
  FileText,
  FlaskConical,
  Globe,
  GripVertical,
  Info,
  Layers,
  Lightbulb,
  ListChecks,
  Maximize2,
  Minus,
  Pencil,
  Play,
  Plus,
  Redo2,
  RotateCcw,
  Shield,
  ShieldAlert,
  Shrink,
  Sparkles,
  SquareCode,
  Target,
  Trash2,
  Undo2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";

interface CanvasGroup {
  name: string;
  kind: string;
  entriesText: string;
  url: string;
  interval: number;
  timeout: number;
  tolerance: number;
}

interface Entry {
  id: string;
  raw: string;
}

interface ParsedRule {
  type: string;
  payload: string;
  target: string;
  options: string[];
  valid: boolean;
  error: string;
}

interface RuleTypeMeta {
  type: string;
  groupLabel: string;
  label: string;
  desc: string;
  example: string;
  placeholder: string;
  common: boolean;
  noResolve: boolean;
}

interface RulePreset {
  id: string;
  title: string;
  description: string;
  icon: typeof Shield;
  rules: string[];
}

interface BoundsBox {
  key: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

interface HistorySnapshot {
  rulesText: string;
  groups: CanvasGroup[];
  providers: RuleProvider[];
}

const props = withDefaults(
  defineProps<{
    rulesText: string;
    groups: CanvasGroup[];
    providers: RuleProvider[];
    validation: RuleValidation | null;
    validationStale?: boolean;
  }>(),
  { validationStale: false },
);

const emit = defineEmits<{
  (e: "update:rulesText", value: string): void;
  (e: "update:groups", value: CanvasGroup[]): void;
  (e: "update:providers", value: RuleProvider[]): void;
  (e: "notify", msg: string, tone?: "ok" | "err"): void;
}>();

const BUILTIN_TARGETS = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"];
const NODE_W = 304;
const RULE_START_Y = 108;
const RULE_STEP = 142;
const START_H = 56;
const NODE_GAP = 26;

function normalizeNewlines(value: string): string {
  return value.replace(/\r\n?/g, "\n");
}

function classifyLine(raw: string): "blank" | "comment" | "rule" {
  const line = raw.trim();
  if (!line) return "blank";
  if (line.startsWith("#") || line.startsWith(";") || line.startsWith("//")) return "comment";
  return "rule";
}

function splitRuleFields(line: string): string[] {
  const fields: string[] = [];
  let current = "";
  let depth = 0;
  for (const ch of line) {
    if (ch === "(") depth += 1;
    else if (ch === ")") depth -= 1;
    if (ch === "," && depth <= 0) {
      fields.push(current.trim());
      current = "";
    } else {
      current += ch;
    }
  }
  fields.push(current.trim());
  return fields;
}

function canonicalTarget(raw: string): string {
  const trimmed = raw.trim();
  const upper = trimmed.toUpperCase();
  return BUILTIN_TARGETS.includes(upper) ? upper : trimmed;
}

function parseRule(raw: string): ParsedRule {
  const line = raw.trim();
  const fields = splitRuleFields(line);
  const type = (fields[0] ?? "").toUpperCase();
  if (!type) return { type: "", payload: "", target: "", options: [], valid: false, error: t("规则类型不能为空") };
  if (isFallbackType(type)) {
    const target = canonicalTarget(fields[1] ?? "");
    return {
      type,
      payload: "",
      target,
      options: [],
      valid: Boolean(target),
      error: target ? "" : t("请填写策略或策略组"),
    };
  }
  const payload = fields[1] ?? "";
  const target = canonicalTarget(fields[2] ?? "");
  const options = fields.slice(3).map((item) => item.trim().toLowerCase()).filter(Boolean);
  const valid = Boolean(type && payload && target);
  return {
    type,
    payload,
    target,
    options,
    valid,
    error: valid ? "" : t("规则需要「类型,内容,策略」三部分"),
  };
}

function isFallbackType(type: string): boolean {
  return type === "MATCH" || type === "FINAL";
}

function splitEntries(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split(/[\n`]+/)) {
    const value = raw.trim();
    if (!value || seen.has(value)) continue;
    seen.add(value);
    out.push(value);
  }
  return out;
}

function entriesToText(list: Entry[]): string {
  return list.map((entry) => entry.raw).join("\n");
}

let idSeq = 0;
function nextEntryId(): string {
  idSeq += 1;
  return `rule-entry-${idSeq}`;
}

function linesToEntries(text: string): Entry[] {
  return normalizeNewlines(text)
    .split("\n")
    .map((raw) => ({ id: nextEntryId(), raw }));
}

function canonicalRuleKey(line: string): string {
  const fields = splitRuleFields(line.trim());
  if (!fields.length) return "";
  fields[0] = (fields[0] ?? "").trim().toUpperCase();
  const targetIndex = isFallbackType(fields[0]) ? 1 : 2;
  if (fields[targetIndex] !== undefined) fields[targetIndex] = canonicalTarget(fields[targetIndex]!);
  return fields.join(",");
}

// -----------------------------------------------------------------------------
// 词条与条目解析
// -----------------------------------------------------------------------------

const entries = ref<Entry[]>(linesToEntries(props.rulesText));
const sourceText = ref(normalizeNewlines(props.rulesText));
const sourceMode = ref(false);
const sourceTextareaRef = ref<HTMLTextAreaElement | null>(null);
const sourceGutterRef = ref<HTMLElement | null>(null);
let sourceHistoryPushed = false;

function commitEntries() {
  const text = entriesToText(entries.value);
  sourceText.value = text;
  emit("update:rulesText", text);
}

const RULE_TYPE_META = computed<RuleTypeMeta[]>(() => [
  {
    type: "DOMAIN", groupLabel: t("域名匹配"), label: t("精确域名"),
    desc: t("只匹配完全相同的域名，例如 example.com。"), example: "example.com", placeholder: "example.com",
    common: true, noResolve: false,
  },
  {
    type: "DOMAIN-SUFFIX", groupLabel: t("域名匹配"), label: t("域名后缀"),
    desc: t("匹配域名本身及其所有子域名，最常用。"), example: "example.com", placeholder: "example.com",
    common: true, noResolve: false,
  },
  {
    type: "DOMAIN-KEYWORD", groupLabel: t("域名匹配"), label: t("域名关键词"),
    desc: t("域名中包含该关键词即命中，范围较宽，建议谨慎使用。"), example: "ads", placeholder: "ads",
    common: true, noResolve: false,
  },
  {
    type: "DOMAIN-WILDCARD", groupLabel: t("域名匹配"), label: t("域名通配符"),
    desc: t("支持 * 和 ? 通配符，例如 *.example.com。"), example: "*.example.com", placeholder: "*.example.com",
    common: true, noResolve: false,
  },
  {
    type: "DOMAIN-REGEX", groupLabel: t("域名匹配"), label: t("域名正则"),
    desc: t("使用正则表达式匹配域名，灵活但更复杂。"), example: "^ad[0-9]+\\.example\\.com$", placeholder: "^ad[0-9]+\\.example\\.com$",
    common: false, noResolve: false,
  },
  {
    type: "IP-CIDR", groupLabel: t("IP 与地区"), label: t("IPv4 网段"),
    desc: t("匹配一个 IPv4 网段，可附加 no-resolve 避免解析域名。"), example: "10.0.0.0/8", placeholder: "10.0.0.0/8",
    common: true, noResolve: true,
  },
  {
    type: "IP-CIDR6", groupLabel: t("IP 与地区"), label: t("IPv6 网段"),
    desc: t("匹配一个 IPv6 网段，可附加 no-resolve 避免解析域名。"), example: "2001:db8::/32", placeholder: "2001:db8::/32",
    common: true, noResolve: true,
  },
  {
    type: "GEOIP", groupLabel: t("IP 与地区"), label: t("IP 所属地区"),
    desc: t("根据 IP 地理位置匹配，例如 CN 或 LAN。"), example: "CN", placeholder: "CN",
    common: true, noResolve: true,
  },
  {
    type: "GEOSITE", groupLabel: t("IP 与地区"), label: t("GeoSite 分类"),
    desc: t("按 GeoSite 域名分类匹配，例如 category-ads-all。"), example: "category-ads-all", placeholder: "category-ads-all",
    common: true, noResolve: false,
  },
  {
    type: "IP-ASN", groupLabel: t("IP 与地区"), label: t("IP ASN"),
    desc: t("按自治系统编号匹配，例如 13335。"), example: "13335", placeholder: "13335",
    common: false, noResolve: true,
  },
  {
    type: "SRC-IP-CIDR", groupLabel: t("IP 与地区"), label: t("源 IPv4 网段"),
    desc: t("按请求来源的 IPv4 网段匹配。"), example: "192.168.0.0/16", placeholder: "192.168.0.0/16",
    common: false, noResolve: true,
  },
  {
    type: "SRC-GEOIP", groupLabel: t("IP 与地区"), label: t("源 IP 地区"),
    desc: t("按请求来源 IP 的地理位置匹配。"), example: "CN", placeholder: "CN",
    common: false, noResolve: true,
  },
  {
    type: "DST-PORT", groupLabel: t("端口与进程"), label: t("目标端口"),
    desc: t("匹配请求的目标端口或端口范围，例如 443 或 8000-9000。"), example: "443", placeholder: t("例如 {value}", { value: "443 / 8000-9000" }),
    common: true, noResolve: false,
  },
  {
    type: "SRC-PORT", groupLabel: t("端口与进程"), label: t("源端口"),
    desc: t("匹配请求的源端口或端口范围。"), example: "8080", placeholder: t("例如 {value}", { value: "8080 / 8000-9000" }),
    common: false, noResolve: false,
  },
  {
    type: "PROCESS-NAME", groupLabel: t("端口与进程"), label: t("进程名"),
    desc: t("按客户端进程名称匹配，主要适用于桌面客户端。"), example: "Telegram", placeholder: "Telegram",
    common: true, noResolve: false,
  },
  {
    type: "PROCESS-PATH", groupLabel: t("端口与进程"), label: t("进程路径"),
    desc: t("按客户端进程路径匹配，主要适用于桌面客户端。"), example: "/usr/bin/curl", placeholder: "/usr/bin/curl",
    common: false, noResolve: false,
  },
  {
    type: "RULE-SET", groupLabel: t("规则集与逻辑"), label: t("规则集"),
    desc: t("引用左侧「规则集」中配置的远程规则集名称。"), example: "ads", placeholder: t("规则集名称"),
    common: true, noResolve: false,
  },
  {
    type: "AND", groupLabel: t("规则集与逻辑"), label: t("逻辑组合"),
    desc: t("用 AND / OR / NOT 组合多条子规则。"), example: "((DOMAIN,example.com),(NETWORK,UDP))", placeholder: "((DOMAIN,example.com),(NETWORK,UDP))",
    common: false, noResolve: false,
  },
  {
    type: "OR", groupLabel: t("规则集与逻辑"), label: t("逻辑组合"),
    desc: t("用 AND / OR / NOT 组合多条子规则。"), example: "((DOMAIN,example.com),(DOMAIN,example.org))", placeholder: "((DOMAIN,example.com),(DOMAIN,example.org))",
    common: false, noResolve: false,
  },
  {
    type: "NOT", groupLabel: t("规则集与逻辑"), label: t("逻辑组合"),
    desc: t("用 AND / OR / NOT 组合多条子规则。"), example: "((DOMAIN,example.com))", placeholder: "((DOMAIN,example.com))",
    common: false, noResolve: false,
  },
  {
    type: "NETWORK", groupLabel: t("端口与进程"), label: t("网络类型"),
    desc: t("按网络类型匹配，例如 TCP 或 UDP。"), example: "UDP", placeholder: "TCP / UDP",
    common: false, noResolve: false,
  },
  {
    type: "UID", groupLabel: t("端口与进程"), label: t("用户 ID"),
    desc: t("按操作系统用户 ID 匹配。"), example: "1000", placeholder: "1000",
    common: false, noResolve: false,
  },
  {
    type: "SUB-RULE", groupLabel: t("规则集与逻辑"), label: t("子规则"),
    desc: t("引用另一个子规则策略。"), example: "./sub-rule", placeholder: "./sub-rule",
    common: false, noResolve: false,
  },
  {
    type: "INNER", groupLabel: t("规则集与逻辑"), label: t("内部规则"),
    desc: t("Clash 内部匹配类型，按需使用。"), example: "example.com", placeholder: "example.com",
    common: false, noResolve: false,
  },
  {
    type: "MATCH", groupLabel: t("兜底"), label: t("最终兜底"),
    desc: t("所有规则都未命中时使用，必须是最后一条规则。"), example: "", placeholder: "",
    common: true, noResolve: false,
  },
  {
    type: "FINAL", groupLabel: t("兜底"), label: t("最终兜底（FINAL）"),
    desc: t("MATCH 的别名，效果相同，必须是最后一条规则。"), example: "", placeholder: "",
    common: false, noResolve: false,
  },
]);

const metaMap = computed(() => new Map(RULE_TYPE_META.value.map((meta) => [meta.type, meta])));

function groupKindOptions() {
  return [
    { value: "select", label: t("手动选择（select）") },
    { value: "url-test", label: t("自动测速（url-test）") },
    { value: "fallback", label: t("故障转移（fallback）") },
    { value: "load-balance", label: t("负载均衡（load-balance）") },
  ];
}
const GROUP_KIND_OPTIONS = computed(() => groupKindOptions());
const BEHAVIOR_OPTIONS = computed(() => [
  { value: "classical", label: t("classical（完整规则）") },
  { value: "domain", label: t("domain（域名列表）") },
  { value: "ipcidr", label: t("ipcidr（IP 网段）") },
]);
const FORMAT_OPTIONS = computed(() => [
  { value: "text", label: t("text（纯文本列表）") },
  { value: "yaml", label: t("yaml（规则集 YAML）") },
]);

function groupKindLabel(kind: string): string {
  return GROUP_KIND_OPTIONS.value.find((item) => item.value === kind)?.label ?? kind;
}

const issuesByLine = computed(() => {
  const map = new Map<number, { errors: RuleIssue[]; warnings: RuleIssue[] }>();
  const add = (issue: RuleIssue) => {
    if (issue.field !== "rules" || issue.line == null) return;
    let bucket = map.get(issue.line);
    if (!bucket) {
      bucket = { errors: [], warnings: [] };
      map.set(issue.line, bucket);
    }
    if (issue.severity === "error") bucket.errors.push(issue);
    else bucket.warnings.push(issue);
  };
  props.validation?.errors.forEach(add);
  props.validation?.warnings.forEach(add);
  return map;
});

const ruleEntries = computed(() => {
  let ruleNumber = 0;
  return entries.value
    .filter((entry) => classifyLine(entry.raw) === "rule")
    .map((entry) => {
      ruleNumber += 1;
      const parsed = parseRule(entry.raw);
      const bucket = issuesByLine.value.get(ruleNumber);
      return {
        entry,
        ruleNumber,
        parsed,
        meta: metaMap.value.get(parsed.type),
        errors: bucket?.errors ?? [],
        warnings: bucket?.warnings ?? [],
      };
    });
});

const ruleOrderKey = computed(() => ruleEntries.value.map((rule) => rule.entry.id).join("|"));
const ruleRenderKey = computed(() =>
  ruleEntries.value
    .map((rule) => `${rule.entry.id}:${rule.entry.raw}:${rule.errors.length}:${rule.warnings.length}`)
    .join("|"),
);

function ruleFamily(type: string): string {
  if (["DOMAIN", "DOMAIN-SUFFIX", "DOMAIN-KEYWORD", "DOMAIN-REGEX", "DOMAIN-WILDCARD"].includes(type)) return "domain";
  if (["IP-CIDR", "IP-CIDR6", "IP-ASN", "GEOIP", "SRC-IP-CIDR", "SRC-GEOIP", "GEOSITE"].includes(type)) return "ip";
  if (["DST-PORT", "SRC-PORT", "PROCESS-NAME", "PROCESS-PATH", "NETWORK", "UID"].includes(type)) return "app";
  if (["RULE-SET", "SUB-RULE", "INNER"].includes(type)) return "ruleset";
  if (["AND", "OR", "NOT"].includes(type)) return "logic";
  if (isFallbackType(type)) return "final";
  return "other";
}

function targetClass(target: string): string {
  const upper = target.trim().toUpperCase();
  if (upper === "DIRECT") return "is-direct";
  if (upper.startsWith("REJECT")) return "is-reject";
  if (upper === "PASS" || upper === "COMPATIBLE") return "is-pass";
  return "is-group";
}

function nodePayload(rule: { parsed: ParsedRule; meta?: RuleTypeMeta }): string {
  if (isFallbackType(rule.parsed.type)) return t("其余全部流量");
  return rule.parsed.payload || "—";
}

function issueTitle(rule: { errors: RuleIssue[]; warnings: RuleIssue[] }): string {
  return [...rule.errors, ...rule.warnings].map((issue) => issue.message).join("\n");
}

// -----------------------------------------------------------------------------
// 目标与模板
// -----------------------------------------------------------------------------

const groupNames = computed(() => props.groups.map((group) => group.name.trim()).filter(Boolean));
const providerNames = computed(() => props.providers.map((provider) => provider.name.trim()).filter(Boolean));
const builderTargets = computed(() => Array.from(new Set([...groupNames.value, ...BUILTIN_TARGETS])));

// 通过码点拼出中文策略组名称关键词，用于自动匹配已配置的策略组；避免被 i18n 扫描器误判为界面文案。
function cnKeyword(...codes: number[]): string {
  return String.fromCodePoint(...codes);
}
const GROUP_KEYWORDS = {
  direct: [cnKeyword(0x76f4, 0x8fde), "direct"],
  reject: [cnKeyword(0x62e6, 0x622a), cnKeyword(0x5e7f, 0x544a), "block", "reject"],
  proxy: [
    cnKeyword(0x8282, 0x70b9, 0x9009, 0x62e9),
    cnKeyword(0x81ea, 0x52a8, 0x9009, 0x62e9),
    "proxy",
    "select",
    cnKeyword(0x9009, 0x62e9),
  ],
  final: [cnKeyword(0x6f0f, 0x7f51), cnKeyword(0x515c, 0x5e95), "final", "match", cnKeyword(0x9ed8, 0x8ba4)],
};

function pickGroup(keywords: string[], fallback: string): string {
  const found = groupNames.value.find((name) => keywords.some((kw) => name.toLowerCase().includes(kw.toLowerCase())));
  return found ?? fallback;
}

const presetTargets = computed(() => ({
  direct: pickGroup(GROUP_KEYWORDS.direct, "DIRECT"),
  reject: pickGroup(GROUP_KEYWORDS.reject, "REJECT"),
  proxy: pickGroup(GROUP_KEYWORDS.proxy, groupNames.value[0] ?? "DIRECT"),
  final: pickGroup(GROUP_KEYWORDS.final, groupNames.value[groupNames.value.length - 1] ?? "DIRECT"),
}));

function withTarget(ruleType: string, payload: string, target: string, noResolve = false): string {
  return isFallbackType(ruleType)
    ? `${ruleType},${canonicalTarget(target)}`
    : `${ruleType},${payload},${canonicalTarget(target)}${noResolve ? ",no-resolve" : ""}`;
}

const hasFallbackRule = computed(() => ruleEntries.value.some((rule) => isFallbackType(rule.parsed.type)));

const rulePresets = computed<RulePreset[]>(() => {
  const { direct, reject, proxy, final } = presetTargets.value;
  const presets: RulePreset[] = [
    {
      id: "local",
      title: t("局域网与基础防泄漏"),
      description: t("让本机、局域网和私有地址直连，避免流量被错误代理。"),
      icon: Shield,
      rules: [
        withTarget("DOMAIN-SUFFIX", "local", direct),
        withTarget("IP-CIDR", "127.0.0.0/8", direct, true),
        withTarget("IP-CIDR", "10.0.0.0/8", direct, true),
        withTarget("IP-CIDR", "172.16.0.0/12", direct, true),
        withTarget("IP-CIDR", "192.168.0.0/16", direct, true),
        withTarget("IP-CIDR6", "::1/128", direct, true),
        withTarget("GEOIP", "LAN", direct, true),
      ],
    },
    {
      id: "ads",
      title: t("广告与追踪拦截"),
      description: t("拦截常见广告与追踪域名，可按需替换为广告策略组。"),
      icon: ShieldAlert,
      rules: [
        withTarget("DOMAIN-KEYWORD", "doubleclick", reject),
        withTarget("DOMAIN-SUFFIX", "googlesyndication.com", reject),
        withTarget("DOMAIN-SUFFIX", "googleadservices.com", reject),
        withTarget("DOMAIN-SUFFIX", "adnxs.com", reject),
        withTarget("DOMAIN-SUFFIX", "taboola.com", reject),
        withTarget("DOMAIN-SUFFIX", "outbrain.com", reject),
      ],
    },
    {
      id: "china",
      title: t("国内常用网站直连"),
      description: t("让常用国内站点和 .cn 域名走直连策略。"),
      icon: Globe,
      rules: [
        withTarget("DOMAIN-SUFFIX", "cn", direct),
        withTarget("DOMAIN-SUFFIX", "baidu.com", direct),
        withTarget("DOMAIN-SUFFIX", "qq.com", direct),
        withTarget("DOMAIN-SUFFIX", "taobao.com", direct),
        withTarget("DOMAIN-SUFFIX", "jd.com", direct),
        withTarget("DOMAIN-SUFFIX", "bilibili.com", direct),
        withTarget("DOMAIN-SUFFIX", "weibo.com", direct),
      ],
    },
    {
      id: "streaming",
      title: t("流媒体分流"),
      description: t("将常见流媒体服务交给代理策略组。"),
      icon: Play,
      rules: [
        withTarget("DOMAIN-SUFFIX", "netflix.com", proxy),
        withTarget("DOMAIN-SUFFIX", "netflix.net", proxy),
        withTarget("DOMAIN-SUFFIX", "nflxvideo.net", proxy),
        withTarget("DOMAIN-SUFFIX", "disneyplus.com", proxy),
        withTarget("DOMAIN-SUFFIX", "hbomax.com", proxy),
        withTarget("DOMAIN-SUFFIX", "youtube.com", proxy),
        withTarget("DOMAIN-SUFFIX", "spotify.com", proxy),
      ],
    },
    {
      id: "ai",
      title: t("AI 服务分流"),
      description: t("将常见 AI 服务域名交给代理策略组。"),
      icon: Sparkles,
      rules: [
        withTarget("DOMAIN-SUFFIX", "openai.com", proxy),
        withTarget("DOMAIN-SUFFIX", "chatgpt.com", proxy),
        withTarget("DOMAIN-SUFFIX", "anthropic.com", proxy),
        withTarget("DOMAIN-SUFFIX", "claude.ai", proxy),
        withTarget("DOMAIN-SUFFIX", "gemini.google.com", proxy),
        withTarget("DOMAIN-SUFFIX", "generativelanguage.googleapis.com", proxy),
      ],
    },
  ];
  if (!hasFallbackRule.value) {
    presets.push({
      id: "fallback",
      title: t("补齐最终兜底规则"),
      description: t("为所有未命中流量添加最终兜底 MATCH 规则。"),
      icon: Target,
      rules: [withTarget("MATCH", "", final)],
    });
  }
  return presets;
});

// -----------------------------------------------------------------------------
// 历史记录
// -----------------------------------------------------------------------------

const undoStack = ref<HistorySnapshot[]>([]);
const redoStack = ref<HistorySnapshot[]>([]);

function cloneGroups(groups: CanvasGroup[]): CanvasGroup[] {
  return groups.map((group) => ({ ...group }));
}

function cloneProviders(providers: RuleProvider[]): RuleProvider[] {
  return providers.map((provider) => ({ ...provider }));
}

function snapshotState(): HistorySnapshot {
  return { rulesText: entriesToText(entries.value), groups: cloneGroups(props.groups), providers: cloneProviders(props.providers) };
}

function pushHistory() {
  undoStack.value.push(snapshotState());
  if (undoStack.value.length > 60) undoStack.value.shift();
  redoStack.value = [];
}

async function restoreSnapshot(snapshot: HistorySnapshot) {
  entries.value = linesToEntries(snapshot.rulesText);
  sourceText.value = normalizeNewlines(snapshot.rulesText);
  emit("update:rulesText", sourceText.value);
  emit("update:groups", cloneGroups(snapshot.groups));
  emit("update:providers", cloneProviders(snapshot.providers));
  clearSelection();
  await nextTick();
  ensurePositions();
  measureNodes();
}

const canUndo = computed(() => undoStack.value.length > 0);
const canRedo = computed(() => redoStack.value.length > 0);

async function undo() {
  const snapshot = undoStack.value.pop();
  if (!snapshot) return;
  redoStack.value.push(snapshotState());
  await restoreSnapshot(snapshot);
}

async function redo() {
  const snapshot = redoStack.value.pop();
  if (!snapshot) return;
  undoStack.value.push(snapshotState());
  await restoreSnapshot(snapshot);
}

// -----------------------------------------------------------------------------
// 画布视图、节点布局与拖拽
// -----------------------------------------------------------------------------

const viewportRef = ref<HTMLElement | null>(null);
const worldRef = ref<HTMLElement | null>(null);
const toolbarRef = ref<HTMLElement | null>(null);
const viewportSize = reactive({ w: 0, h: 0 });
const positions = reactive<Record<string, { x: number; y: number }>>({});
const nodeSizes = reactive<Record<string, { w: number; h: number }>>({});
const nodeZ = reactive<Record<string, number>>({});
let nodeZTop = 1;
const manualLayout = ref(false);
const draggingNodeId = ref<string | null>(null);
const fullscreen = ref(false);
const panning = ref(false);
const easing = ref(false);
const zoom = ref(0.95);
const panX = ref(0);
const panY = ref(0);
let viewportObserver: ResizeObserver | null = null;
let measureRaf: number | null = null;
let easeTimer: number | null = null;

const zoomPercent = computed(() => `${Math.round(zoom.value * 100)}%`);
const worldStyle = computed(() => ({ transform: `translate(${panX.value}px, ${panY.value}px) scale(${zoom.value})` }));
const canvasBackgroundStyle = computed(() => ({
  backgroundPosition: `${panX.value}px ${panY.value}px`,
  backgroundSize: `${24 * zoom.value}px ${24 * zoom.value}px`,
}));

function clampZoom(value: number): number {
  return Math.min(1.8, Math.max(0.25, value));
}

function updateViewportSize() {
  const el = viewportRef.value;
  if (!el) return;
  viewportSize.w = el.clientWidth;
  viewportSize.h = el.clientHeight;
}

function canvasSafeInsets(): { top: number; bottom: number } {
  const toolbar = toolbarRef.value;
  const top = toolbar ? toolbar.offsetTop + toolbar.offsetHeight + 14 : 60;
  return { top: Math.max(56, top), bottom: 56 };
}

function defaultPosition(index: number): { x: number; y: number } {
  return { x: 0, y: RULE_START_Y + index * RULE_STEP };
}

function assignDefaultPositions() {
  const rules = ruleEntries.value;
  const active = new Set(rules.map((rule) => rule.entry.id));
  for (const key of Object.keys(positions)) {
    if (!active.has(key)) delete positions[key];
  }
  for (const key of Object.keys(nodeZ)) {
    if (!active.has(key)) delete nodeZ[key];
  }
  rules.forEach((rule, index) => {
    if (!positions[rule.entry.id]) positions[rule.entry.id] = defaultPosition(index);
  });
}

function autoLayout() {
  for (const key of Object.keys(positions)) delete positions[key];
  ruleEntries.value.forEach((rule, index) => {
    positions[rule.entry.id] = defaultPosition(index);
  });
  manualLayout.value = false;
  void nextTick(() => measureNodes());
}

function ensurePositions() {
  const rules = ruleEntries.value;
  const active = new Set(rules.map((rule) => rule.entry.id));
  for (const key of Object.keys(positions)) {
    if (!active.has(key)) delete positions[key];
  }
  const hasAny = rules.some((rule) => Boolean(positions[rule.entry.id]));
  if (!hasAny) {
    assignDefaultPositions();
    return;
  }
  const missing = rules.filter((rule) => !positions[rule.entry.id]);
  if (!missing.length) return;
  if (!manualLayout.value) {
    assignDefaultPositions();
    return;
  }
  let maxBottom = 0;
  for (const rule of rules) {
    const pos = positions[rule.entry.id];
    if (!pos) continue;
    const size = nodeSizes[rule.entry.id] ?? { w: NODE_W, h: 114 };
    maxBottom = Math.max(maxBottom, pos.y + size.h);
  }
  let y = maxBottom + NODE_GAP;
  for (const rule of missing) {
    positions[rule.entry.id] = { x: 0, y };
    y += (nodeSizes[rule.entry.id]?.h ?? 114) + NODE_GAP;
  }
}

function measureNodes() {
  const world = worldRef.value;
  if (!world) return;
  world.querySelectorAll<HTMLElement>("[data-node-id]").forEach((el) => {
    const id = el.dataset.nodeId;
    if (!id) return;
    const w = el.offsetWidth || NODE_W;
    const h = el.offsetHeight || 114;
    const prev = nodeSizes[id];
    if (!prev || prev.w !== w || prev.h !== h) nodeSizes[id] = { w, h };
  });
}

function scheduleMeasure() {
  if (typeof window === "undefined" || measureRaf !== null) return;
  measureRaf = window.requestAnimationFrame(() => {
    measureRaf = null;
    measureNodes();
  });
}

function bringNodeToFront(id: string) {
  nodeZTop += 1;
  nodeZ[id] = nodeZTop;
}

function nodeStyle(id: string) {
  const pos = positions[id] ?? { x: 0, y: RULE_START_Y };
  const zIndex = draggingNodeId.value === id ? 100000 : (nodeZ[id] ?? 1);
  return { left: `${pos.x}px`, top: `${pos.y}px`, zIndex };
}

function startEasing() {
  easing.value = true;
  if (easeTimer !== null) window.clearTimeout(easeTimer);
  easeTimer = window.setTimeout(() => {
    easing.value = false;
    easeTimer = null;
  }, 240);
}

function centerTopView() {
  const width = viewportSize.w || 0;
  const nextZoom = width > 0 && width < 520 ? 0.76 : 0.95;
  zoom.value = nextZoom;
  panX.value = width / 2 - (NODE_W / 2) * nextZoom;
  panY.value = canvasSafeInsets().top;
}

function zoomAt(factor: number, cx: number, cy: number) {
  const next = clampZoom(zoom.value * factor);
  const worldX = (cx - panX.value) / zoom.value;
  const worldY = (cy - panY.value) / zoom.value;
  zoom.value = next;
  panX.value = cx - worldX * next;
  panY.value = cy - worldY * next;
}

function zoomBy(factor: number) {
  zoomAt(factor, viewportSize.w / 2, viewportSize.h / 2);
}

const fallbackGhost = computed<BoundsBox | null>(() => {
  if (hasFallbackRule.value) return null;
  const rules = ruleEntries.value;
  let y = RULE_START_Y;
  if (rules.length) {
    const last = rules[rules.length - 1]!;
    const pos = positions[last.entry.id] ?? defaultPosition(rules.length - 1);
    const size = nodeSizes[last.entry.id] ?? { w: NODE_W, h: 114 };
    y = pos.y + size.h + NODE_GAP;
  }
  return { key: "__fallback", x: 0, y, w: NODE_W, h: 72 };
});

const canvasNodes = computed<BoundsBox[]>(() => {
  const list: BoundsBox[] = [{ key: "__entry", x: 0, y: 0, w: NODE_W, h: START_H }];
  for (const rule of ruleEntries.value) {
    const pos = positions[rule.entry.id] ?? { x: 0, y: RULE_START_Y };
    const size = nodeSizes[rule.entry.id] ?? { w: NODE_W, h: 114 };
    list.push({ key: rule.entry.id, x: pos.x, y: pos.y, w: size.w, h: size.h });
  }
  const ghost = fallbackGhost.value;
  if (ghost) list.push(ghost);
  return list;
});

interface CanvasEdge {
  key: string;
  d: string;
  handleX: number;
  handleY: number;
  targetRuleId: string | null;
  draggable: boolean;
}

const movableRuleEntries = computed(() =>
  ruleEntries.value.filter((rule) => !isFallbackType(rule.parsed.type)),
);

const canvasEdges = computed<CanvasEdge[]>(() => {
  const nodes = canvasNodes.value;
  const movableCount = movableRuleEntries.value.length;
  const out: CanvasEdge[] = [];
  for (let index = 0; index < nodes.length - 1; index += 1) {
    const a = nodes[index]!;
    const b = nodes[index + 1]!;
    const x1 = Math.round(a.x + a.w / 2);
    const y1 = Math.round(a.y + a.h);
    const x2 = Math.round(b.x + b.w / 2);
    const y2 = Math.round(b.y);
    const direction = y2 >= y1 ? 1 : -1;
    const curve = Math.max(24, Math.min(84, Math.abs(y2 - y1) * 0.5));
    const d = `M ${x1} ${y1} C ${x1} ${Math.round(y1 + curve * direction)}, ${x2} ${Math.round(y2 - curve * direction)}, ${x2} ${y2}`;
    const targetRule =
      b.key === "__entry"
        ? null
        : (ruleEntries.value.find((rule) => rule.entry.id === b.key) ?? null);
    const draggable = Boolean(
      targetRule && !isFallbackType(targetRule.parsed.type) && movableCount > 1,
    );
    out.push({
      key: `${a.key}->${b.key}`,
      d,
      handleX: Math.round((x1 + x2) / 2),
      handleY: Math.round((y1 + y2) / 2),
      targetRuleId: targetRule?.entry.id ?? null,
      draggable,
    });
  }
  return out;
});

const draggableEdges = computed(() => canvasEdges.value.filter((edge) => edge.draggable));

const edgeDragState = reactive<{
  active: boolean;
  ruleId: string | null;
  targetIndex: number;
  indicator: { x: number; y: number; w: number } | null;
}>({
  active: false,
  ruleId: null,
  targetIndex: 0,
  indicator: null,
});

let edgeDrag: {
  ruleId: string;
  pointerId: number;
  originalIndex: number;
  targetIndex: number;
} | null = null;

function edgeTargetNumber(edge: CanvasEdge): number {
  return ruleEntries.value.find((rule) => rule.entry.id === edge.targetRuleId)?.ruleNumber ?? 0;
}

function clientYToWorldY(clientY: number): number {
  const el = viewportRef.value;
  if (!el) return 0;
  return (clientY - el.getBoundingClientRect().top - panY.value) / zoom.value;
}

function updateEdgeDragIndicator(clientY: number) {
  if (!edgeDrag) return;
  const movable = movableRuleEntries.value;
  const others = movable.filter((rule) => rule.entry.id !== edgeDrag!.ruleId);
  const worldY = clientYToWorldY(clientY);
  let insertAt = others.findIndex((rule) => {
    const entryIndex = ruleEntries.value.findIndex((item) => item.entry.id === rule.entry.id);
    const pos = positions[rule.entry.id] ?? defaultPosition(entryIndex);
    const size = nodeSizes[rule.entry.id] ?? { w: NODE_W, h: 114 };
    return worldY < pos.y + size.h / 2;
  });
  if (insertAt < 0) insertAt = others.length;
  edgeDrag.targetIndex = insertAt;
  edgeDragState.targetIndex = insertAt;
  if (insertAt < others.length) {
    const ref = others[insertAt]!;
    const entryIndex = ruleEntries.value.findIndex((item) => item.entry.id === ref.entry.id);
    const pos = positions[ref.entry.id] ?? defaultPosition(entryIndex);
    const size = nodeSizes[ref.entry.id] ?? { w: NODE_W, h: 114 };
    edgeDragState.indicator = {
      x: Math.round(pos.x - 10),
      y: Math.round(pos.y - NODE_GAP / 2),
      w: Math.round(size.w + 20),
    };
  } else if (others.length) {
    const ref = others[others.length - 1]!;
    const entryIndex = ruleEntries.value.findIndex((item) => item.entry.id === ref.entry.id);
    const pos = positions[ref.entry.id] ?? defaultPosition(entryIndex);
    const size = nodeSizes[ref.entry.id] ?? { w: NODE_W, h: 114 };
    edgeDragState.indicator = {
      x: Math.round(pos.x - 10),
      y: Math.round(pos.y + size.h + NODE_GAP / 2),
      w: Math.round(size.w + 20),
    };
  } else {
    edgeDragState.indicator = null;
  }
}

function onEdgePointerDown(edge: CanvasEdge, event: PointerEvent) {
  if (event.button !== 0 || !edge.draggable || !edge.targetRuleId) return;
  event.preventDefault();
  cancelContextMenuIfOpen();
  cancelLongPress();
  const movable = movableRuleEntries.value;
  const originalIndex = movable.findIndex((rule) => rule.entry.id === edge.targetRuleId);
  if (originalIndex < 0) return;
  edgeDrag = {
    ruleId: edge.targetRuleId,
    pointerId: event.pointerId,
    originalIndex,
    targetIndex: originalIndex,
  };
  edgeDragState.active = true;
  edgeDragState.ruleId = edge.targetRuleId;
  edgeDragState.targetIndex = originalIndex;
  updateEdgeDragIndicator(event.clientY);
  window.addEventListener("pointermove", onEdgePointerMove);
  window.addEventListener("pointerup", onEdgePointerUp);
  window.addEventListener("pointercancel", onEdgePointerUp);
}

function onEdgePointerMove(event: PointerEvent) {
  if (!edgeDrag || event.pointerId !== edgeDrag.pointerId) return;
  event.preventDefault();
  updateEdgeDragIndicator(event.clientY);
}

function stopEdgeDrag() {
  edgeDrag = null;
  edgeDragState.active = false;
  edgeDragState.ruleId = null;
  edgeDragState.indicator = null;
  window.removeEventListener("pointermove", onEdgePointerMove);
  window.removeEventListener("pointerup", onEdgePointerUp);
  window.removeEventListener("pointercancel", onEdgePointerUp);
}

function reorderRuleByMovableIndex(ruleId: string, insertAt: number) {
  const movable = movableRuleEntries.value;
  const currentIndex = movable.findIndex((rule) => rule.entry.id === ruleId);
  if (currentIndex < 0) return;
  const others = movable.filter((rule) => rule.entry.id !== ruleId);
  const clamped = Math.max(0, Math.min(insertAt, others.length));
  if (clamped === currentIndex) return;
  const ordered = [...others.slice(0, clamped), movable[currentIndex]!, ...others.slice(clamped)];
  const slotIndices = movable.map((rule) =>
    entries.value.findIndex((entry) => entry.id === rule.entry.id),
  );
  if (slotIndices.some((entryIndex) => entryIndex < 0)) return;
  pushHistory();
  slotIndices.forEach((entryIndex, index) => {
    entries.value[entryIndex] = ordered[index]!.entry;
  });
  commitEntries();
  void nextTick(() => {
    if (!manualLayout.value) autoLayout();
    else ensurePositions();
    measureNodes();
  });
  emit("notify", t("已调整规则顺序"), "ok");
}

function onEdgePointerUp(event: PointerEvent) {
  if (!edgeDrag || event.pointerId !== edgeDrag.pointerId) return;
  const { ruleId, targetIndex } = edgeDrag;
  stopEdgeDrag();
  reorderRuleByMovableIndex(ruleId, targetIndex);
}

function fitView() {
  void nextTick(() => {
    updateViewportSize();
    measureNodes();
    const nodes = canvasNodes.value;
    if (!nodes.length || viewportSize.w <= 0 || viewportSize.h <= 0) return;
    const minX = Math.min(...nodes.map((node) => node.x));
    const maxX = Math.max(...nodes.map((node) => node.x + node.w));
    const minY = Math.min(...nodes.map((node) => node.y));
    const maxY = Math.max(...nodes.map((node) => node.y + node.h));
    const padding = 32;
    const insets = canvasSafeInsets();
    const availableW = Math.max(120, viewportSize.w - padding * 2);
    const availableH = Math.max(120, viewportSize.h - insets.top - insets.bottom);
    const nextZoom = clampZoom(
      Math.min(availableW / Math.max(1, maxX - minX), availableH / Math.max(1, maxY - minY)),
    );
    startEasing();
    zoom.value = nextZoom;
    panX.value = (viewportSize.w - (maxX - minX) * nextZoom) / 2 - minX * nextZoom;
    panY.value = insets.top + (availableH - (maxY - minY) * nextZoom) / 2 - minY * nextZoom;
  });
}

function resetLayout() {
  autoLayout();
  void nextTick(() => fitView());
}

function toggleFullscreen() {
  fullscreen.value = !fullscreen.value;
  cancelContextMenuIfOpen();
  void nextTick(() => {
    updateViewportSize();
    measureNodes();
  });
}

function onFullscreenKeydown(event: KeyboardEvent) {
  if (!fullscreen.value || event.key !== "Escape") return;
  if (contextMenu.open || helpOpen.value) return;
  event.preventDefault();
  toggleFullscreen();
}

function focusNode(id: string) {
  void nextTick(() => {
    const pos = positions[id];
    if (!pos) return;
    measureNodes();
    const size = nodeSizes[id] ?? { w: NODE_W, h: 114 };
    const insets = canvasSafeInsets();
    const inspectorSpace = inspectorOpen.value && viewportSize.w >= 960 ? 340 : 0;
    const centerX = (viewportSize.w - inspectorSpace) / 2;
    const centerY = insets.top + Math.max(80, viewportSize.h - insets.top - insets.bottom) / 2;
    startEasing();
    panX.value = centerX - (pos.x + size.w / 2) * zoom.value;
    panY.value = centerY - (pos.y + size.h / 2) * zoom.value;
  });
}

interface NodeDragState {
  id: string;
  pointerId: number;
  startX: number;
  startY: number;
  originX: number;
  originY: number;
  moved: boolean;
  fromTouch: boolean;
}

let nodeDrag: NodeDragState | null = null;
let panState: { pointerId: number; startX: number; startY: number; originX: number; originY: number } | null = null;

function stopNodeDrag() {
  nodeDrag = null;
  draggingNodeId.value = null;
  window.removeEventListener("pointermove", onNodePointerMove);
  window.removeEventListener("pointerup", onNodePointerUp);
  window.removeEventListener("pointercancel", onNodePointerUp);
}

function stopCanvasPan() {
  panState = null;
  panning.value = false;
  window.removeEventListener("pointermove", onCanvasPointerMove);
  window.removeEventListener("pointerup", onCanvasPointerUp);
  window.removeEventListener("pointercancel", onCanvasPointerUp);
}

function onNodePointerDown(id: string, event: PointerEvent) {
  if (event.button !== 0) return;
  bringNodeToFront(id);
  const target = event.target as HTMLElement | null;
  if (target?.closest("button, a, input, textarea, select")) return;
  const fromTouch = event.pointerType === "touch";
  // 触摸端延迟到抬手且未触发长按时再选中，避免长按菜单弹出时连带打开属性面板。
  if (!fromTouch) selectRule(id);
  const pos = positions[id] ?? defaultPosition(0);
  nodeDrag = {
    id,
    pointerId: event.pointerId,
    startX: event.clientX,
    startY: event.clientY,
    originX: pos.x,
    originY: pos.y,
    moved: false,
    fromTouch,
  };
  draggingNodeId.value = id;
  window.addEventListener("pointermove", onNodePointerMove);
  window.addEventListener("pointerup", onNodePointerUp);
  window.addEventListener("pointercancel", onNodePointerUp);
  if (event.pointerType === "touch") startLongPress(event, "node", id);
}

function onNodePointerMove(event: PointerEvent) {
  if (!nodeDrag || event.pointerId !== nodeDrag.pointerId) return;
  if (handleLongPressMove(event)) return;
  const dx = (event.clientX - nodeDrag.startX) / zoom.value;
  const dy = (event.clientY - nodeDrag.startY) / zoom.value;
  if (!nodeDrag.moved && Math.hypot(dx, dy) * zoom.value < 3) return;
  nodeDrag.moved = true;
  manualLayout.value = true;
  positions[nodeDrag.id] = {
    x: Math.round(nodeDrag.originX + dx),
    y: Math.round(nodeDrag.originY + dy),
  };
}

function onNodePointerUp(event: PointerEvent) {
  if (!nodeDrag || event.pointerId !== nodeDrag.pointerId) return;
  const { id, fromTouch } = nodeDrag;
  cancelLongPress();
  stopNodeDrag();
  if (fromTouch) selectRule(id);
}

function onCanvasPointerDown(event: PointerEvent) {
  const target = event.target as HTMLElement | null;
  if (
    target?.closest(
      "[data-canvas-node], .st-canvas-toolbar, .st-rule-inspector, .st-canvas-status, .st-canvas-issues, .st-source-editor, .st-canvas-hint, button, a, input, textarea, select, [role=button]",
    )
  ) {
    return;
  }
  if (event.button !== 0 && event.button !== 1) return;
  event.preventDefault();
  cancelContextMenuIfOpen();
  panState = {
    pointerId: event.pointerId,
    startX: event.clientX,
    startY: event.clientY,
    originX: panX.value,
    originY: panY.value,
  };
  panning.value = true;
  window.addEventListener("pointermove", onCanvasPointerMove);
  window.addEventListener("pointerup", onCanvasPointerUp);
  window.addEventListener("pointercancel", onCanvasPointerUp);
  if (event.pointerType === "touch") startLongPress(event, "canvas");
}

function onCanvasPointerMove(event: PointerEvent) {
  if (!panState || event.pointerId !== panState.pointerId) return;
  if (handleLongPressMove(event)) return;
  panX.value = panState.originX + (event.clientX - panState.startX);
  panY.value = panState.originY + (event.clientY - panState.startY);
}

function onCanvasPointerUp(event: PointerEvent) {
  if (!panState || event.pointerId !== panState.pointerId) return;
  cancelLongPress();
  stopCanvasPan();
}

function onCanvasWheel(event: WheelEvent) {
  const target = event.target as HTMLElement | null;
  if (target?.closest(".st-source-editor, .st-rule-inspector, .st-canvas-issues")) return;
  event.preventDefault();
  cancelContextMenuIfOpen();
  if (event.ctrlKey || event.metaKey) {
    const el = viewportRef.value;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    zoomAt(Math.exp(-event.deltaY * 0.0015), event.clientX - rect.left, event.clientY - rect.top);
  } else {
    panX.value -= event.deltaX;
    panY.value -= event.deltaY;
  }
}

// -----------------------------------------------------------------------------
// 右键菜单与移动端长按快捷操作
// -----------------------------------------------------------------------------

const LONG_PRESS_DELAY = 520;
const LONG_PRESS_MOVE_TOLERANCE = 9;

interface ContextMenuItem {
  key: string;
  label: string;
  icon: typeof Pencil;
  danger?: boolean;
  disabled?: boolean;
  dividerBefore?: boolean;
  action: () => void;
}

const contextMenu = reactive({
  open: false,
  x: 0,
  y: 0,
  originX: 0,
  originY: 0,
  kind: "canvas" as "canvas" | "rule",
  ruleId: null as string | null,
});
const contextMenuRef = ref<HTMLElement | null>(null);
let contextMenuDismissBound = false;

let longPressTimer: number | null = null;
let longPressOrigin: {
  x: number;
  y: number;
  pointerId: number;
  kind: "node" | "canvas";
  ruleId: string | null;
} | null = null;
let lastTouchPointerAt = 0;

function cancelLongPress() {
  if (longPressTimer !== null) {
    window.clearTimeout(longPressTimer);
    longPressTimer = null;
  }
  longPressOrigin = null;
}

function startLongPress(event: PointerEvent, kind: "node" | "canvas", ruleId: string | null = null) {
  cancelLongPress();
  if (event.pointerType !== "touch") return;
  lastTouchPointerAt = performance.now();
  const pointerId = event.pointerId;
  longPressOrigin = {
    x: event.clientX,
    y: event.clientY,
    pointerId,
    kind,
    ruleId,
  };
  longPressTimer = window.setTimeout(() => {
    longPressTimer = null;
    const origin = longPressOrigin;
    if (!origin || origin.pointerId !== pointerId) return;
    longPressOrigin = null;
    if (origin.kind === "node" && origin.ruleId) {
      stopNodeDrag();
      openContextMenu(origin.x, origin.y, "rule", origin.ruleId);
    } else {
      stopCanvasPan();
      openContextMenu(origin.x, origin.y, "canvas", null);
    }
    if (typeof navigator !== "undefined" && typeof navigator.vibrate === "function") {
      try {
        navigator.vibrate(10);
      } catch {
        // 忽略不支持震动的环境
      }
    }
  }, LONG_PRESS_DELAY);
}

function handleLongPressMove(event: PointerEvent): boolean {
  if (!longPressOrigin || event.pointerId !== longPressOrigin.pointerId) return false;
  const distance = Math.hypot(event.clientX - longPressOrigin.x, event.clientY - longPressOrigin.y);
  if (distance > LONG_PRESS_MOVE_TOLERANCE) {
    cancelLongPress();
    return false;
  }
  return true;
}

function isEditableContextTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return Boolean(
    target.closest(
      ".st-rule-inspector, .st-source-editor, .st-canvas-toolbar, .st-canvas-status, .st-canvas-issues, .st-canvas-context-menu, input, textarea, select, [contenteditable='true']",
    ),
  );
}

function onCanvasContextMenu(event: MouseEvent) {
  const target = event.target as HTMLElement | null;
  if (isEditableContextTarget(target)) return;
  event.preventDefault();
  const fromRecentTouch = performance.now() - lastTouchPointerAt < 1000;
  if (fromRecentTouch && contextMenu.open) return;
  cancelLongPress();
  cancelContextMenuIfOpen();
  const nodeEl = target?.closest<HTMLElement>("[data-node-id]");
  const nodeId = nodeEl?.dataset.nodeId;
  if (nodeId) {
    bringNodeToFront(nodeId);
    openContextMenu(event.clientX, event.clientY, "rule", nodeId);
  } else {
    openContextMenu(event.clientX, event.clientY, "canvas", null);
  }
}

function openContextMenu(
  x: number,
  y: number,
  kind: "canvas" | "rule",
  ruleId: string | null,
) {
  closeContextMenu();
  contextMenu.kind = kind;
  contextMenu.ruleId = ruleId;
  contextMenu.originX = x;
  contextMenu.originY = y;
  contextMenu.x = x;
  contextMenu.y = y;
  contextMenu.open = true;
  bindContextMenuDismiss();
  void nextTick(() => {
    clampContextMenu();
    focusFirstContextMenuItem();
  });
}

function clampContextMenu() {
  const el = contextMenuRef.value;
  if (!el) return;
  const margin = 8;
  const rect = el.getBoundingClientRect();
  const maxX = Math.max(margin, window.innerWidth - rect.width - margin);
  const maxY = Math.max(margin, window.innerHeight - rect.height - margin);
  contextMenu.x = Math.round(Math.min(Math.max(margin, contextMenu.originX), maxX));
  contextMenu.y = Math.round(Math.min(Math.max(margin, contextMenu.originY), maxY));
}

function focusFirstContextMenuItem() {
  const first = contextMenuRef.value?.querySelector<HTMLButtonElement>(
    '[role="menuitem"]:not(:disabled)',
  );
  first?.focus({ preventScroll: true });
}

function unbindContextMenuDismiss() {
  if (!contextMenuDismissBound) return;
  window.removeEventListener("pointerdown", onContextMenuOutsidePointer, true);
  window.removeEventListener("keydown", onContextMenuWindowKeydown, true);
  window.removeEventListener("resize", closeContextMenu);
  window.removeEventListener("scroll", onContextMenuWindowScroll, true);
  window.removeEventListener("blur", closeContextMenu);
  contextMenuDismissBound = false;
}

function closeContextMenu() {
  if (!contextMenu.open) return;
  contextMenu.open = false;
  contextMenu.ruleId = null;
  unbindContextMenuDismiss();
}

function cancelContextMenuIfOpen() {
  if (contextMenu.open) closeContextMenu();
}

function bindContextMenuDismiss() {
  if (contextMenuDismissBound) return;
  window.addEventListener("pointerdown", onContextMenuOutsidePointer, true);
  window.addEventListener("keydown", onContextMenuWindowKeydown, true);
  window.addEventListener("resize", closeContextMenu);
  window.addEventListener("scroll", onContextMenuWindowScroll, true);
  window.addEventListener("blur", closeContextMenu);
  contextMenuDismissBound = true;
}

function onContextMenuOutsidePointer(event: PointerEvent) {
  const target = event.target as Element | null;
  if (target && target.closest(".st-canvas-context-menu")) return;
  closeContextMenu();
}

function onContextMenuWindowKeydown(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  event.preventDefault();
  event.stopPropagation();
  closeContextMenu();
}

function onContextMenuWindowScroll(event: Event) {
  const target = event.target as Node | null;
  const menu = contextMenuRef.value;
  if (menu && target && (target === menu || menu.contains(target))) return;
  closeContextMenu();
}

function onContextMenuKeydown(event: KeyboardEvent) {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
  event.preventDefault();
  const items = Array.from(
    contextMenuRef.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)') ??
      [],
  );
  if (!items.length) return;
  const index = items.indexOf(document.activeElement as HTMLButtonElement);
  let nextIndex = 0;
  if (event.key === "ArrowDown") nextIndex = index < 0 ? 0 : (index + 1) % items.length;
  else if (event.key === "ArrowUp") nextIndex = index < 0 ? items.length - 1 : (index - 1 + items.length) % items.length;
  else if (event.key === "End") nextIndex = items.length - 1;
  items[nextIndex]?.focus();
}

function runContextMenuAction(item: ContextMenuItem) {
  if (item.disabled) return;
  closeContextMenu();
  item.action();
}

async function copyRuleLineText(entry: Entry) {
  try {
    await copyToClipboard(entry.raw);
    emit("notify", t("已复制规则文本"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

function parseClipboardRuleLines(text: string): string[] {
  const seen = new Set(ruleEntries.value.map((rule) => canonicalRuleKey(rule.entry.raw)));
  const lines: string[] = [];
  let fallbackTaken = hasFallbackRule.value;
  for (const raw of normalizeNewlines(text).split("\n")) {
    const line = raw.trim();
    if (!line || !line.includes(",")) continue;
    const parsed = parseRule(line);
    if (!parsed.valid || !/^[A-Z][A-Z0-9-]*$/.test(parsed.type)) continue;
    if (isFallbackType(parsed.type)) {
      if (fallbackTaken) continue;
      fallbackTaken = true;
    }
    const key = canonicalRuleKey(line);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    lines.push(line);
  }
  return lines;
}

async function pasteRulesFromClipboard() {
  if (!navigator.clipboard?.readText) {
    emit("notify", t("无法读取剪贴板，请使用源码模式粘贴"), "err");
    return;
  }
  let text = "";
  try {
    text = await navigator.clipboard.readText();
  } catch {
    emit("notify", t("无法读取剪贴板，请使用源码模式粘贴"), "err");
    return;
  }
  const lines = parseClipboardRuleLines(text);
  if (!lines.length) {
    emit("notify", t("剪贴板中没有可识别的新规则"), "err");
    return;
  }
  pushHistory();
  const createdIds = insertRuleLines(lines);
  commitEntries();
  await nextTick();
  if (!manualLayout.value) autoLayout();
  else ensurePositions();
  measureNodes();
  emit("notify", t("已粘贴 {count} 条规则", { count: lines.length }), "ok");
  const firstId = createdIds[0];
  if (firstId) {
    selectedRuleId.value = firstId;
    loadRuleFormFrom(selectedRule.value);
    focusNode(firstId);
  }
}

const contextMenuRule = computed(() => {
  if (!contextMenu.open || contextMenu.kind !== "rule" || !contextMenu.ruleId) return null;
  return ruleEntries.value.find((rule) => rule.entry.id === contextMenu.ruleId) ?? null;
});

const contextMenuTargetGroupIndex = computed(() => {
  const rule = contextMenuRule.value;
  if (!rule) return -1;
  return props.groups.findIndex((group) => group.name.trim() === rule.parsed.target);
});

const contextMenuItems = computed<ContextMenuItem[]>(() => {
  if (!contextMenu.open) return [];
  if (contextMenu.kind === "rule") {
    const rule = contextMenuRule.value;
    if (!rule) return [];
    const fallback = isFallbackType(rule.parsed.type);
    const items: ContextMenuItem[] = [
      {
        key: "edit",
        label: t("编辑规则"),
        icon: Pencil,
        action: () => {
          selectRule(rule.entry.id);
          focusNode(rule.entry.id);
        },
      },
      {
        key: "move-up",
        label: t("上移"),
        icon: ArrowUp,
        disabled: !canMoveRule(rule, -1),
        action: () => moveRule(rule.entry.id, -1),
      },
      {
        key: "move-down",
        label: t("下移"),
        icon: ArrowDown,
        disabled: !canMoveRule(rule, 1),
        action: () => moveRule(rule.entry.id, 1),
      },
      {
        key: "duplicate",
        label: t("复制规则"),
        icon: Copy,
        disabled: fallback,
        action: () => {
          if (selectedRuleId.value !== rule.entry.id) selectRule(rule.entry.id);
          void duplicateSelectedRule();
        },
      },
      {
        key: "copy-line",
        label: t("复制规则文本"),
        icon: ClipboardCopy,
        action: () => void copyRuleLineText(rule.entry),
      },
    ];
    const groupIndex = contextMenuTargetGroupIndex.value;
    if (groupIndex >= 0) {
      items.push({
        key: "edit-group",
        label: t("编辑策略组「{target}」", { target: rule.parsed.target }),
        icon: Layers,
        dividerBefore: true,
        action: () => {
          sidebarTab.value = "groups";
          selectGroup(groupIndex);
        },
      });
    }
    items.push({
      key: "delete",
      label: t("删除规则"),
      icon: Trash2,
      danger: true,
      dividerBefore: true,
      action: () => {
        if (selectedRuleId.value !== rule.entry.id) selectRule(rule.entry.id);
        void deleteSelectedRule();
      },
    });
    return items;
  }
  const items: ContextMenuItem[] = [
    {
      key: "add",
      label: t("添加规则"),
      icon: Plus,
      action: () => openAddRule("DOMAIN-SUFFIX"),
    },
  ];
  if (!hasFallbackRule.value) {
    items.push({
      key: "add-fallback",
      label: t("补齐兜底规则"),
      icon: Target,
      action: () => openAddRule("MATCH"),
    });
  }
  items.push({
    key: "paste",
    label: t("粘贴规则"),
    icon: ClipboardPaste,
    action: () => void pasteRulesFromClipboard(),
  });
  items.push({
    key: "undo",
    label: t("撤销"),
    icon: Undo2,
    dividerBefore: true,
    disabled: !canUndo.value,
    action: () => void undo(),
  });
  items.push({
    key: "redo",
    label: t("重做"),
    icon: Redo2,
    disabled: !canRedo.value,
    action: () => void redo(),
  });
  items.push({
    key: "fit",
    label: t("适应画布"),
    icon: Maximize2,
    dividerBefore: true,
    action: () => fitView(),
  });
  items.push({
    key: "arrange",
    label: t("自动整理"),
    icon: RotateCcw,
    action: () => resetLayout(),
  });
  items.push({
    key: "help",
    label: t("规则语法速查"),
    icon: Lightbulb,
    action: () => {
      helpOpen.value = true;
    },
  });
  return items;
});

// -----------------------------------------------------------------------------
// 左侧面板与模板
// -----------------------------------------------------------------------------

const sidebarTab = ref<"guide" | "groups" | "providers" | "test">("guide");
const helpOpen = ref(false);

const sidebarTabs = computed(() => [
  { key: "guide" as const, label: t("新手向导"), icon: Sparkles },
  { key: "groups" as const, label: t("策略组"), icon: Layers },
  { key: "providers" as const, label: t("规则集"), icon: FileText },
  { key: "test" as const, label: t("命中测试"), icon: FlaskConical },
]);

function insertRuleLines(lines: string[]): string[] {
  const normalEntries: Entry[] = [];
  const fallbackEntries: Entry[] = [];
  for (const line of lines) {
    const entry = { id: nextEntryId(), raw: line.trim() };
    if (isFallbackType(parseRule(entry.raw).type)) fallbackEntries.push(entry);
    else normalEntries.push(entry);
  }
  const createdIds: string[] = [];
  if (normalEntries.length) {
    let insertAt = entries.value.findIndex(
      (entry) => classifyLine(entry.raw) === "rule" && isFallbackType(parseRule(entry.raw).type),
    );
    if (insertAt < 0) insertAt = entries.value.length;
    entries.value.splice(insertAt, 0, ...normalEntries);
    createdIds.push(...normalEntries.map((entry) => entry.id));
  }
  if (fallbackEntries.length) {
    entries.value.push(...fallbackEntries);
    createdIds.push(...fallbackEntries.map((entry) => entry.id));
  }
  return createdIds;
}

async function applyPreset(preset: RulePreset) {
  const existing = new Set(ruleEntries.value.map((rule) => canonicalRuleKey(rule.entry.raw)));
  const fresh: string[] = [];
  for (const line of preset.rules) {
    const key = canonicalRuleKey(line);
    if (!key || existing.has(key)) continue;
    existing.add(key);
    fresh.push(line);
  }
  if (!fresh.length) {
    emit("notify", t("模板规则已全部存在"), "ok");
    return;
  }
  pushHistory();
  const createdIds = insertRuleLines(fresh);
  commitEntries();
  await nextTick();
  if (!manualLayout.value) autoLayout();
  else ensurePositions();
  measureNodes();
  emit("notify", t("已添加 {count} 条规则", { count: fresh.length }), "ok");
  const firstId = createdIds[0];
  if (firstId) {
    selectRule(firstId);
    focusNode(firstId);
  }
}

function toggleSourceMode() {
  sourceMode.value = !sourceMode.value;
  if (!sourceMode.value) {
    void nextTick(() => {
      measureNodes();
      ensurePositions();
    });
  }
}

function onSourceFocus() {
  sourceHistoryPushed = false;
}

function onSourceBlur() {
  sourceHistoryPushed = false;
}

function onSourceInput(event: Event) {
  const value = normalizeNewlines((event.target as HTMLTextAreaElement).value);
  if (!sourceHistoryPushed) {
    pushHistory();
    sourceHistoryPushed = true;
  }
  sourceText.value = value;
  emit("update:rulesText", value);
}

function syncSourceScroll() {
  if (sourceGutterRef.value && sourceTextareaRef.value) {
    sourceGutterRef.value.scrollTop = sourceTextareaRef.value.scrollTop;
  }
}

const sourceLineNumbers = computed(() => {
  const count = sourceText.value.split(/\r?\n/).length;
  return Array.from({ length: Math.max(count, 1) }, (_, index) => index + 1).join("\n");
});

// -----------------------------------------------------------------------------
// 规则属性面板
// -----------------------------------------------------------------------------

const selectedRuleId = ref<string | null>(null);
const selectedGroupIndex = ref<number | null>(null);
const selectedProviderIndex = ref<number | null>(null);
const addingRule = ref(false);
const showAllTypes = ref(false);
const ruleFormError = ref("");
const ruleForm = reactive({
  type: "DOMAIN-SUFFIX",
  payload: "",
  target: "",
  noResolve: false,
});

const inspectorMode = computed<"rule" | "new-rule" | "group" | "provider" | null>(() => {
  if (addingRule.value) return "new-rule";
  if (selectedRuleId.value) return "rule";
  if (selectedGroupIndex.value !== null) return "group";
  if (selectedProviderIndex.value !== null) return "provider";
  return null;
});
const inspectorOpen = computed(() => inspectorMode.value !== null);
const selectedRule = computed(() => ruleEntries.value.find((rule) => rule.entry.id === selectedRuleId.value) ?? null);
const currentMeta = computed(() => metaMap.value.get(ruleForm.type) ?? RULE_TYPE_META.value[0]!);
const ruleNeedsPayload = computed(() => !isFallbackType(ruleForm.type));
const ruleSupportsNoResolve = computed(() => Boolean(currentMeta.value?.noResolve));
const visibleRuleTypes = computed(() =>
  RULE_TYPE_META.value.filter((meta) => showAllTypes.value || meta.common || meta.type === ruleForm.type),
);
const ruleTypeOptions = computed(() =>
  visibleRuleTypes.value.map((meta) => ({ value: meta.type, label: `${meta.type} · ${meta.label}` })),
);
const ruleFormPreviewLine = computed(() => {
  const target = ruleForm.target.trim() || "…";
  if (isFallbackType(ruleForm.type)) return `${ruleForm.type},${canonicalTarget(target) && target !== "…" ? canonicalTarget(target) : target}`;
  const payload = ruleForm.payload.trim() || "…";
  const parts = [ruleForm.type, payload, target === "…" ? target : canonicalTarget(target)];
  if (ruleForm.noResolve && ruleSupportsNoResolve.value) parts.push("no-resolve");
  return parts.join(",");
});
const ruleFormSentence = computed(() => {
  const target = ruleForm.target.trim() || "…";
  if (isFallbackType(ruleForm.type)) {
    return t("其余所有未命中流量交给「{target}」", { target });
  }
  const payload = ruleForm.payload.trim() || "…";
  return t("当匹配「{payload}」时，交给「{target}」处理", { payload, target });
});
const ruleFormTargetDefined = computed(() => {
  const target = ruleForm.target.trim();
  return !target || builderTargets.value.includes(target);
});
const ruleFormTargetOptions = computed(() => {
  const values = [...builderTargets.value];
  const current = ruleForm.target.trim();
  if (current && !values.includes(current)) values.push(current);
  return values.map((value) => ({ value, label: value }));
});
const ruleFormTargetChips = computed(() => builderTargets.value.slice(0, 10));

watch(
  () => ruleForm.type,
  () => {
    const meta = metaMap.value.get(ruleForm.type);
    if (!meta?.noResolve) ruleForm.noResolve = false;
    if (isFallbackType(ruleForm.type)) ruleForm.payload = "";
    ruleFormError.value = "";
  },
);

function defaultRuleTarget(): string {
  const proxy = presetTargets.value.proxy;
  if (proxy && builderTargets.value.includes(proxy)) return proxy;
  return groupNames.value[0] ?? "DIRECT";
}

function defaultFallbackTarget(): string {
  return presetTargets.value.final || groupNames.value[groupNames.value.length - 1] || "DIRECT";
}

function clearSelection() {
  selectedRuleId.value = null;
  selectedGroupIndex.value = null;
  selectedProviderIndex.value = null;
  addingRule.value = false;
  ruleFormError.value = "";
  groupFormError.value = "";
  providerFormError.value = "";
}

function loadRuleFormFrom(rule: { parsed: ParsedRule } | null) {
  if (!rule) return;
  ruleForm.type = rule.parsed.type || "DOMAIN-SUFFIX";
  ruleForm.payload = rule.parsed.payload;
  ruleForm.target = rule.parsed.target || defaultRuleTarget();
  ruleForm.noResolve = rule.parsed.options.includes("no-resolve");
  ruleFormError.value = "";
  const meta = metaMap.value.get(ruleForm.type);
  if (!meta || !meta.common) showAllTypes.value = true;
}

function selectRule(id: string) {
  bringNodeToFront(id);
  selectedRuleId.value = id;
  selectedGroupIndex.value = null;
  selectedProviderIndex.value = null;
  addingRule.value = false;
  showIssues.value = false;
  loadRuleFormFrom(selectedRule.value);
}

function openAddRule(type = "DOMAIN-SUFFIX") {
  selectedRuleId.value = null;
  selectedGroupIndex.value = null;
  selectedProviderIndex.value = null;
  addingRule.value = true;
  ruleForm.type = type.toUpperCase();
  ruleForm.payload = "";
  ruleForm.target = isFallbackType(ruleForm.type) ? defaultFallbackTarget() : defaultRuleTarget();
  ruleForm.noResolve = false;
  ruleFormError.value = "";
  const meta = metaMap.value.get(ruleForm.type);
  if (!meta || !meta.common) showAllTypes.value = true;
  showIssues.value = false;
}

function chooseTarget(target: string) {
  ruleForm.target = target;
  ruleFormError.value = "";
}

async function applyRuleForm() {
  const target = ruleForm.target.trim();
  if (!target) {
    ruleFormError.value = t("请填写策略或策略组");
    return;
  }
  const type = ruleForm.type.toUpperCase();
  let line: string;
  if (isFallbackType(type)) {
    line = `${type},${canonicalTarget(target)}`;
  } else {
    const payload = ruleForm.payload.trim();
    if (!payload) {
      ruleFormError.value = t("请填写匹配内容");
      return;
    }
    const parts = [type, payload, canonicalTarget(target)];
    if (ruleForm.noResolve && ruleSupportsNoResolve.value) parts.push("no-resolve");
    line = parts.join(",");
  }
  ruleFormError.value = "";
  pushHistory();
  if (addingRule.value) {
    const newId = insertRuleLines([line])[0];
    commitEntries();
    await nextTick();
    if (!manualLayout.value) autoLayout();
    else ensurePositions();
    measureNodes();
    addingRule.value = false;
    if (newId) {
      selectedRuleId.value = newId;
      loadRuleFormFrom(selectedRule.value);
      focusNode(newId);
    }
    emit("notify", t("已添加规则"), "ok");
    return;
  }
  const entry = entries.value.find((item) => item.id === selectedRuleId.value);
  if (!entry) return;
  entry.raw = line;
  commitEntries();
  await nextTick();
  measureNodes();
  loadRuleFormFrom(selectedRule.value);
  emit("notify", t("规则已更新"), "ok");
}

async function deleteSelectedRule() {
  const id = selectedRuleId.value;
  if (!id) return;
  const index = entries.value.findIndex((entry) => entry.id === id);
  if (index < 0) return;
  pushHistory();
  entries.value.splice(index, 1);
  commitEntries();
  selectedRuleId.value = null;
  await nextTick();
  if (!manualLayout.value) autoLayout();
  else ensurePositions();
  measureNodes();
  emit("notify", t("已删除规则"), "ok");
}

async function duplicateSelectedRule() {
  const id = selectedRuleId.value;
  const rule = selectedRule.value;
  if (!id || !rule || isFallbackType(rule.parsed.type)) return;
  const index = entries.value.findIndex((entry) => entry.id === id);
  if (index < 0) return;
  pushHistory();
  const copy: Entry = { id: nextEntryId(), raw: entries.value[index]!.raw };
  entries.value.splice(index + 1, 0, copy);
  commitEntries();
  await nextTick();
  if (!manualLayout.value) autoLayout();
  else ensurePositions();
  measureNodes();
  selectRule(copy.id);
  focusNode(copy.id);
  emit("notify", t("已复制规则"), "ok");
}

function canMoveRule(rule: { entry: Entry; parsed: ParsedRule }, direction: -1 | 1): boolean {
  const rules = ruleEntries.value;
  const index = rules.findIndex((item) => item.entry.id === rule.entry.id);
  if (index < 0) return false;
  if (isFallbackType(rule.parsed.type)) return false;
  const targetIndex = index + direction;
  if (targetIndex < 0 || targetIndex >= rules.length) return false;
  const other = rules[targetIndex]!;
  return !isFallbackType(other.parsed.type);
}

function moveRule(id: string, direction: -1 | 1) {
  const rules = ruleEntries.value;
  const index = rules.findIndex((rule) => rule.entry.id === id);
  if (index < 0) return;
  const rule = rules[index]!;
  if (!canMoveRule(rule, direction)) return;
  const other = rules[index + direction]!;
  const posA = entries.value.findIndex((entry) => entry.id === rule.entry.id);
  const posB = entries.value.findIndex((entry) => entry.id === other.entry.id);
  if (posA < 0 || posB < 0) return;
  pushHistory();
  const temp = entries.value[posA]!;
  entries.value[posA] = entries.value[posB]!;
  entries.value[posB] = temp;
  commitEntries();
  void nextTick(() => {
    if (!manualLayout.value) autoLayout();
    measureNodes();
  });
}

// -----------------------------------------------------------------------------
// 策略组 / 规则集属性面板
// -----------------------------------------------------------------------------

const groupForm = reactive<CanvasGroup>({
  name: "",
  kind: "select",
  entriesText: "",
  url: "",
  interval: 300,
  timeout: 0,
  tolerance: 0,
});
const groupFormError = ref("");
const providerForm = reactive<RuleProvider>({
  name: "",
  behavior: "classical",
  format: "text",
  url: "",
  interval: 86400,
});
const providerFormError = ref("");

const selectedGroupRefCount = computed(() => {
  const index = selectedGroupIndex.value;
  if (index === null) return 0;
  const name = props.groups[index]?.name?.trim();
  if (!name) return 0;
  return ruleEntries.value.filter((rule) => rule.parsed.target === name).length;
});

function selectGroup(index: number) {
  selectedRuleId.value = null;
  addingRule.value = false;
  selectedProviderIndex.value = null;
  selectedGroupIndex.value = index;
  sidebarTab.value = "groups";
  const group = props.groups[index];
  if (group) Object.assign(groupForm, { ...group });
  groupFormError.value = "";
  showIssues.value = false;
}

function openNewGroup() {
  pushHistory();
  const group: CanvasGroup = {
    name: t("新策略组 {index}", { index: props.groups.length + 1 }),
    kind: "select",
    entriesText: ".*",
    url: "",
    interval: 300,
    timeout: 0,
    tolerance: 0,
  };
  const next = cloneGroups(props.groups);
  next.push(group);
  emit("update:groups", next);
  selectedRuleId.value = null;
  addingRule.value = false;
  selectedProviderIndex.value = null;
  selectedGroupIndex.value = next.length - 1;
  sidebarTab.value = "groups";
  Object.assign(groupForm, group);
  groupFormError.value = "";
  emit("notify", t("已添加策略组"), "ok");
}

function applyGroup() {
  const index = selectedGroupIndex.value;
  if (index === null) return;
  const name = groupForm.name.trim();
  if (!name) {
    groupFormError.value = t("请填写策略组名称");
    return;
  }
  groupFormError.value = "";
  const previousName = (props.groups[index]?.name ?? "").trim();
  pushHistory();
  const next = cloneGroups(props.groups);
  next[index] = {
    ...groupForm,
    name,
    kind: groupForm.kind,
    entriesText: groupForm.entriesText.trim(),
    url: groupForm.url.trim(),
    interval: Number(groupForm.interval) || 300,
    timeout: Number(groupForm.timeout) || 0,
    tolerance: Number(groupForm.tolerance) || 0,
  };
  if (previousName && previousName !== name) {
    // 策略组改名时同步更新其他策略组成员与规则目标，避免规则目标悬空。
    for (let i = 0; i < next.length; i += 1) {
      if (i === index) continue;
      next[i]!.entriesText = next[i]!.entriesText
        .split(/\r?\n/)
        .map((line) => (line.trim() === previousName ? name : line))
        .join("\n");
    }
    let rulesChanged = false;
    for (const entry of entries.value) {
      if (classifyLine(entry.raw) !== "rule") continue;
      const parsed = parseRule(entry.raw);
      if (parsed.target !== previousName) continue;
      const fields = splitRuleFields(entry.raw);
      fields[isFallbackType(parsed.type) ? 1 : 2] = name;
      entry.raw = fields.join(",");
      rulesChanged = true;
    }
    if (rulesChanged) {
      const text = entriesToText(entries.value);
      sourceText.value = text;
      emit("update:rulesText", text);
    }
  }
  emit("update:groups", next);
  emit("notify", t("已更新策略组"), "ok");
}

function deleteGroup() {
  const index = selectedGroupIndex.value;
  if (index === null) return;
  pushHistory();
  const next = cloneGroups(props.groups).filter((_, i) => i !== index);
  emit("update:groups", next);
  selectedGroupIndex.value = null;
  emit("notify", t("已删除策略组"), "ok");
}

function selectProvider(index: number) {
  selectedRuleId.value = null;
  addingRule.value = false;
  selectedGroupIndex.value = null;
  selectedProviderIndex.value = index;
  sidebarTab.value = "providers";
  const provider = props.providers[index];
  if (provider) Object.assign(providerForm, { ...provider });
  providerFormError.value = "";
  showIssues.value = false;
}

function openNewProvider() {
  pushHistory();
  const provider: RuleProvider = {
    name: t("新规则集 {index}", { index: props.providers.length + 1 }),
    behavior: "classical",
    format: "text",
    url: "",
    interval: 86400,
  };
  const next = cloneProviders(props.providers);
  next.push(provider);
  emit("update:providers", next);
  selectedRuleId.value = null;
  addingRule.value = false;
  selectedGroupIndex.value = null;
  selectedProviderIndex.value = next.length - 1;
  sidebarTab.value = "providers";
  Object.assign(providerForm, provider);
  providerFormError.value = "";
  emit("notify", t("已添加规则集"), "ok");
}

function applyProvider() {
  const index = selectedProviderIndex.value;
  if (index === null) return;
  const name = providerForm.name.trim();
  if (!name) {
    providerFormError.value = t("请填写规则集名称");
    return;
  }
  providerFormError.value = "";
  pushHistory();
  const next = cloneProviders(props.providers);
  next[index] = {
    ...providerForm,
    name,
    behavior: providerForm.behavior,
    format: providerForm.format,
    url: providerForm.url.trim(),
    interval: Number(providerForm.interval) || 86400,
  };
  emit("update:providers", next);
  emit("notify", t("已更新规则集"), "ok");
}

function deleteProvider() {
  const index = selectedProviderIndex.value;
  if (index === null) return;
  pushHistory();
  const next = cloneProviders(props.providers).filter((_, i) => i !== index);
  emit("update:providers", next);
  selectedProviderIndex.value = null;
  emit("notify", t("已删除规则集"), "ok");
}

watch(
  () => props.groups,
  (groups) => {
    if (selectedGroupIndex.value === null) return;
    const group = groups[selectedGroupIndex.value];
    if (group) Object.assign(groupForm, { ...group });
    else selectedGroupIndex.value = null;
  },
  { deep: true },
);

watch(
  () => props.providers,
  (providers) => {
    if (selectedProviderIndex.value === null) return;
    const provider = providers[selectedProviderIndex.value];
    if (provider) Object.assign(providerForm, { ...provider });
    else selectedProviderIndex.value = null;
  },
  { deep: true },
);

watch(
  () => selectedRule.value?.entry.raw,
  (raw) => {
    if (!raw || !selectedRuleId.value || addingRule.value) return;
    if (ruleFormPreviewLine.value !== raw && selectedRule.value) loadRuleFormFrom(selectedRule.value);
  },
);

// -----------------------------------------------------------------------------
// 校验状态与命中测试
// -----------------------------------------------------------------------------

const showIssues = ref(false);
const validationClass = computed(() => {
  if (!props.validation) return "is-idle";
  if (!props.validation.valid) return "is-error";
  if (props.validation.warnings.length > 0) return "is-warn";
  return "is-ok";
});
const validationLabel = computed(() => {
  if (!props.validation) return t("尚未校验");
  if (!props.validation.valid) return t("校验未通过（{count} 个错误）", { count: props.validation.errors.length });
  if (props.validation.warnings.length > 0) return t("校验通过，{count} 条提示", { count: props.validation.warnings.length });
  return t("规则校验通过");
});
const validationIssues = computed(() => [
  ...(props.validation?.errors ?? []),
  ...(props.validation?.warnings ?? []),
]);

function locateIssue(issue: RuleIssue) {
  showIssues.value = false;
  if (issue.field === "proxyGroups") {
    sidebarTab.value = "groups";
    if (props.groups.length > 0) selectGroup(Math.min(selectedGroupIndex.value ?? 0, props.groups.length - 1));
    return;
  }
  if (issue.field === "ruleProviders") {
    sidebarTab.value = "providers";
    if (props.providers.length > 0) selectProvider(Math.min(selectedProviderIndex.value ?? 0, props.providers.length - 1));
    return;
  }
  if (issue.field === "rules" && issue.line != null) {
    const rule = ruleEntries.value.find((item) => item.ruleNumber === issue.line);
    if (rule) {
      selectRule(rule.entry.id);
      focusNode(rule.entry.id);
    }
  }
}

const testValue = ref("");
const testing = ref(false);
const testResult = ref<RuleTestResult | null>(null);
const testError = ref("");
const matchedRuleId = ref<string | null>(null);

function currentContent(): RuleProfileContent {
  const rules = entries.value
    .filter((entry) => classifyLine(entry.raw) === "rule")
    .map((entry) => entry.raw.trim())
    .filter(Boolean);
  return {
    proxyGroups: props.groups.map((group) => ({
      name: group.name.trim(),
      kind: group.kind,
      entries: splitEntries(group.entriesText),
      url: group.url.trim(),
      interval: Number(group.interval) || 300,
      timeout: Number(group.timeout) || 0,
      tolerance: Number(group.tolerance) || 0,
    })),
    ruleProviders: props.providers.map((provider) => ({
      name: provider.name.trim(),
      behavior: provider.behavior,
      format: provider.format,
      url: provider.url.trim(),
      interval: Number(provider.interval) || 86400,
    })),
    rules,
  };
}

async function runTest() {
  if (testing.value) return;
  if (!testValue.value.trim()) {
    testError.value = t("请输入要测试的域名或 IP");
    testResult.value = null;
    return;
  }
  testing.value = true;
  testError.value = "";
  try {
    const res = await api.testRuleProfile({ content: currentContent(), value: testValue.value.trim() });
    testResult.value = res.result;
    const matchedLine = res.result.matched?.lineNumber;
    matchedRuleId.value =
      matchedLine != null
        ? ruleEntries.value.find((rule) => rule.ruleNumber === matchedLine)?.entry.id ?? null
        : null;
    if (matchedRuleId.value) {
      selectRule(matchedRuleId.value);
      focusNode(matchedRuleId.value);
    }
  } catch (err) {
    testResult.value = null;
    matchedRuleId.value = null;
    testError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    testing.value = false;
  }
}

function locateMatchedRule() {
  if (!matchedRuleId.value) return;
  selectRule(matchedRuleId.value);
  focusNode(matchedRuleId.value);
}

const helpGroups = computed(() => {
  const grouped = new Map<string, RuleTypeMeta[]>();
  for (const meta of RULE_TYPE_META.value) {
    const list = grouped.get(meta.groupLabel) ?? [];
    list.push(meta);
    grouped.set(meta.groupLabel, list);
  }
  return [...grouped.entries()].map(([label, items]) => ({ label, items }));
});

// -----------------------------------------------------------------------------
// 数据同步与生命周期
// -----------------------------------------------------------------------------

watch(
  () => props.rulesText,
  (value) => {
    const normalized = normalizeNewlines(value);
    if (normalized === sourceText.value && entriesToText(entries.value) === normalized) return;
    entries.value = linesToEntries(normalized);
    sourceText.value = normalized;
    if (selectedRuleId.value && !entries.value.some((entry) => entry.id === selectedRuleId.value)) {
      selectedRuleId.value = null;
      addingRule.value = false;
    }
    void nextTick(() => {
      ensurePositions();
      measureNodes();
    });
  },
);

watch(ruleOrderKey, async () => {
  await nextTick();
  if (!manualLayout.value) autoLayout();
  else ensurePositions();
  measureNodes();
});

watch(ruleRenderKey, async () => {
  await nextTick();
  measureNodes();
});

watch(sourceMode, async () => {
  await nextTick();
  measureNodes();
});

watch(
  () => [props.rulesText, props.groups, props.providers],
  () => {
    testResult.value = null;
    testError.value = "";
    matchedRuleId.value = null;
  },
  { deep: true },
);

watch(testValue, () => {
  testResult.value = null;
  testError.value = "";
  matchedRuleId.value = null;
});

onMounted(async () => {
  await nextTick();
  updateViewportSize();
  measureNodes();
  assignDefaultPositions();
  measureNodes();
  centerTopView();
  if (typeof ResizeObserver !== "undefined" && viewportRef.value) {
    viewportObserver = new ResizeObserver(() => {
      updateViewportSize();
      scheduleMeasure();
    });
    viewportObserver.observe(viewportRef.value);
  }
  window.addEventListener("resize", scheduleMeasure, { passive: true });
  window.addEventListener("keydown", onFullscreenKeydown);
});

onBeforeUnmount(() => {
  cancelLongPress();
  closeContextMenu();
  stopEdgeDrag();
  window.removeEventListener("keydown", onFullscreenKeydown);
  viewportObserver?.disconnect();
  viewportObserver = null;
  window.removeEventListener("resize", scheduleMeasure);
  window.removeEventListener("pointermove", onNodePointerMove);
  window.removeEventListener("pointerup", onNodePointerUp);
  window.removeEventListener("pointercancel", onNodePointerUp);
  window.removeEventListener("pointermove", onCanvasPointerMove);
  window.removeEventListener("pointerup", onCanvasPointerUp);
  window.removeEventListener("pointercancel", onCanvasPointerUp);
  if (measureRaf !== null) window.cancelAnimationFrame(measureRaf);
  if (easeTimer !== null) window.clearTimeout(easeTimer);
});
</script>

<template>
  <div class="st-rule-canvas-editor" :class="{ 'is-fullscreen': fullscreen }">
    <div class="st-rule-workbench" :class="{ 'has-inspector': inspectorOpen }">
      <aside class="st-rule-sidebar">
        <div class="st-sidebar-tabs" role="tablist" :aria-label="t('规则编辑视图')">
          <button
            v-for="tab in sidebarTabs"
            :key="tab.key"
            type="button"
            role="tab"
            class="st-sidebar-tab"
            :class="{ 'is-active': sidebarTab === tab.key }"
            :aria-selected="sidebarTab === tab.key"
            @click="sidebarTab = tab.key"
          >
            <component :is="tab.icon" class="h-3.5 w-3.5" />
            <span>{{ tab.label }}</span>
          </button>
        </div>

        <div class="st-sidebar-scroll">
          <template v-if="sidebarTab === 'guide'">
            <section class="st-guide-hero">
              <span class="st-guide-icon" aria-hidden="true"><Sparkles class="h-4 w-4" /></span>
              <div class="min-w-0">
                <h3>{{ t("三步开始编写规则") }}</h3>
                <p>{{ t("在画布中添加规则并选择目标策略，校验通过后保存并发布。") }}</p>
              </div>
              <UiButton variant="primary" size="sm" class="w-full justify-center" @click="openAddRule('DOMAIN-SUFFIX')">
                <Plus class="h-3.5 w-3.5" />
                {{ t("添加一条规则") }}
              </UiButton>
              <p class="st-touch-tip">{{ t("长按画布或卡片打开菜单，拖动连线可排序") }}</p>
            </section>

            <section class="st-sidebar-section">
              <header class="st-sidebar-section-head">
                <h4>{{ t("规则模板") }}</h4>
                <span>{{ t("插入到兜底规则之前") }}</span>
              </header>
              <div class="st-preset-list">
                <article v-for="preset in rulePresets" :key="preset.id" class="st-preset-card">
                  <div class="st-preset-main">
                    <span class="st-preset-icon" aria-hidden="true">
                      <component :is="preset.icon" class="h-4 w-4" />
                    </span>
                    <div class="min-w-0">
                      <h5>{{ preset.title }}</h5>
                      <p>{{ preset.description }}</p>
                    </div>
                  </div>
                  <div class="st-preset-preview">
                    <code>{{ preset.rules.slice(0, 2).join("\n") }}</code>
                    <span v-if="preset.rules.length > 2">+{{ preset.rules.length - 2 }}</span>
                  </div>
                  <UiButton variant="quiet" size="sm" class="w-full justify-center" @click="applyPreset(preset)">
                    <Plus class="h-3.5 w-3.5" />
                    {{ t("添加 {count} 条规则", { count: preset.rules.length }) }}
                  </UiButton>
                </article>
              </div>
            </section>

            <button type="button" class="st-help-card" @click="helpOpen = true">
              <span class="st-help-card-icon" aria-hidden="true"><Lightbulb class="h-4 w-4" /></span>
              <span class="min-w-0 flex-1 text-left">
                <strong>{{ t("规则语法速查") }}</strong>
                <small>{{ t("查看常用匹配方式、说明与示例") }}</small>
              </span>
              <ChevronRight class="h-3.5 w-3.5 shrink-0" />
            </button>
          </template>

          <template v-else-if="sidebarTab === 'groups'">
            <header class="st-sidebar-section-head">
              <h4>{{ t("策略组") }}</h4>
              <UiButton variant="quiet" size="sm" @click="openNewGroup">
                <Plus class="h-3.5 w-3.5" />
                {{ t("新建") }}
              </UiButton>
            </header>
            <p class="st-sidebar-note">{{ t("规则命中后会把流量交给这里定义的策略组。") }}</p>
            <div v-if="groups.length === 0" class="st-sidebar-empty">
              <Layers class="h-5 w-5" />
              <strong>{{ t("尚未配置策略组") }}</strong>
              <p>{{ t("策略组决定规则命中后的流量去向，例如节点选择、自动选择、直连或拦截。") }}</p>
              <UiButton variant="quiet" size="sm" @click="openNewGroup">
                <Plus class="h-3.5 w-3.5" />
                {{ t("新建策略组") }}
              </UiButton>
            </div>
            <div v-else class="st-resource-list">
              <button
                v-for="(group, index) in groups"
                :key="index"
                type="button"
                class="st-resource-item"
                :class="{ 'is-active': selectedGroupIndex === index }"
                @click="selectGroup(index)"
              >
                <span class="st-resource-icon st-resource-icon--violet" aria-hidden="true"><Layers class="h-3.5 w-3.5" /></span>
                <span class="min-w-0 flex-1">
                  <span class="st-resource-name">{{ group.name || t("未命名策略组") }}</span>
                  <span class="st-resource-meta">{{ groupKindLabel(group.kind) }} · {{ t("{count} 个成员", { count: splitEntries(group.entriesText).length }) }}</span>
                </span>
                <ChevronRight class="h-3.5 w-3.5 shrink-0" />
              </button>
            </div>
          </template>

          <template v-else-if="sidebarTab === 'providers'">
            <header class="st-sidebar-section-head">
              <h4>{{ t("规则集引用") }}</h4>
              <UiButton variant="quiet" size="sm" @click="openNewProvider">
                <Plus class="h-3.5 w-3.5" />
                {{ t("新建") }}
              </UiButton>
            </header>
            <p class="st-sidebar-note">{{ t("规则集用于 RULE-SET 规则引用远程规则列表，可按需添加。") }}</p>
            <div v-if="providers.length === 0" class="st-sidebar-empty">
              <FileText class="h-5 w-5" />
              <strong>{{ t("尚未添加规则集") }}</strong>
              <p>{{ t("没有规则集时仍可使用 DOMAIN、IP、GEOIP 等内联规则。") }}</p>
              <UiButton variant="quiet" size="sm" @click="openNewProvider">
                <Plus class="h-3.5 w-3.5" />
                {{ t("新建规则集") }}
              </UiButton>
            </div>
            <div v-else class="st-resource-list">
              <button
                v-for="(provider, index) in providers"
                :key="index"
                type="button"
                class="st-resource-item"
                :class="{ 'is-active': selectedProviderIndex === index }"
                @click="selectProvider(index)"
              >
                <span class="st-resource-icon st-resource-icon--teal" aria-hidden="true"><FileText class="h-3.5 w-3.5" /></span>
                <span class="min-w-0 flex-1">
                  <span class="st-resource-name">{{ provider.name || t("未命名规则集") }}</span>
                  <span class="st-resource-meta">{{ provider.behavior }} · {{ provider.format }}</span>
                </span>
                <ChevronRight class="h-3.5 w-3.5 shrink-0" />
              </button>
            </div>
          </template>

          <template v-else>
            <section class="st-test-panel">
              <header class="st-sidebar-section-head">
                <h4>{{ t("离线命中测试") }}</h4>
              </header>
              <p class="st-sidebar-note">{{ t("输入域名或 IP，查看按当前顺序会命中画布中的哪条规则，不会保存或发布。") }}</p>
              <div class="space-y-2">
                <el-input
                  v-model="testValue"
                  class="mono"
                  placeholder="example.com / 203.0.113.9"
                  :aria-label="t('测试域名或 IP')"
                  @keyup.enter="runTest"
                />
                <UiButton variant="primary" size="sm" class="w-full justify-center" :loading="testing" @click="runTest">
                  <Play v-if="!testing" class="h-3.5 w-3.5" />
                  {{ t("测试命中") }}
                </UiButton>
              </div>
              <p class="st-hint">
                {{ t("离线测试支持 DOMAIN、DOMAIN-SUFFIX、DOMAIN-KEYWORD、DOMAIN-WILDCARD 与 IP-CIDR；GEOIP、GEOSITE、RULE-SET、IP-ASN、端口 / 进程及逻辑规则会跳过，不计入命中。") }}
              </p>
              <p v-if="testError" class="st-field-error" role="alert">{{ testError }}</p>
              <div v-else-if="testResult" class="st-test-result">
                <template v-if="testResult.matched">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <el-tag class="st-pill st-pill--ok">{{ t("命中第 {line} 行", { line: testResult.matched.lineNumber }) }}</el-tag>
                    <span class="text-[11.5px] text-ink-2">{{ t("策略：{target}", { target: testResult.matched.target }) }}</span>
                  </div>
                  <p class="mt-1.5 text-[11px] text-ink-3">
                    {{ t("已检查 {checked} 条，跳过 {skipped} 条", { checked: testResult.checked, skipped: testResult.skipped }) }}
                  </p>
                  <code class="mt-2 block break-all rounded-field border border-line bg-surface px-2.5 py-2 text-[11px] leading-relaxed text-ink">{{ testResult.matched.line }}</code>
                  <UiButton v-if="matchedRuleId" variant="quiet" size="sm" class="mt-2 w-full justify-center" @click="locateMatchedRule">
                    <Target class="h-3.5 w-3.5" />
                    {{ t("在画布中定位") }}
                  </UiButton>
                </template>
                <template v-else>
                  <el-tag class="st-pill st-pill--warn">{{ t("未命中任何规则") }}</el-tag>
                  <p class="mt-1.5 text-[11px] text-ink-3">
                    {{ t("已检查 {checked} 条，跳过 {skipped} 条", { checked: testResult.checked, skipped: testResult.skipped }) }}
                  </p>
                </template>
              </div>
            </section>
          </template>
        </div>
      </aside>

      <section
        ref="viewportRef"
        class="st-rule-canvas-shell"
        :class="{ 'is-panning': panning, 'is-easing': easing }"
        :style="canvasBackgroundStyle"
        @pointerdown="onCanvasPointerDown"
        @wheel="onCanvasWheel"
        @contextmenu="onCanvasContextMenu"
      >
        <div ref="toolbarRef" class="st-canvas-toolbar" @pointerdown.stop @wheel.stop>
          <UiButton variant="primary" size="sm" @click="openAddRule('DOMAIN-SUFFIX')">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加规则") }}
          </UiButton>
          <div class="st-canvas-zoom">
            <button type="button" class="st-canvas-tool-btn" :title="t('缩小')" :aria-label="t('缩小')" @click="zoomBy(1 / 1.15)">
              <ZoomOut class="h-3.5 w-3.5" />
            </button>
            <button type="button" class="st-canvas-tool-btn st-canvas-zoom-value" :title="t('适应画布')" @click="fitView">
              {{ zoomPercent }}
            </button>
            <button type="button" class="st-canvas-tool-btn" :title="t('放大')" :aria-label="t('放大')" @click="zoomBy(1.15)">
              <ZoomIn class="h-3.5 w-3.5" />
            </button>
          </div>
          <UiButton variant="quiet" size="sm" @click="fitView">
            <Maximize2 class="h-3.5 w-3.5" />
            {{ t("适应画布") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="resetLayout">
            <RotateCcw class="h-3.5 w-3.5" />
            {{ t("自动整理") }}
          </UiButton>
          <button
            type="button"
            class="st-canvas-tool-btn st-canvas-tool-fullscreen"
            :class="{ 'is-active': fullscreen }"
            :title="fullscreen ? t('退出全屏') : t('全屏')"
            :aria-label="fullscreen ? t('退出全屏') : t('全屏')"
            :aria-pressed="fullscreen"
            @click="toggleFullscreen"
          >
            <Shrink v-if="fullscreen" class="h-4 w-4" />
            <Expand v-else class="h-4 w-4" />
          </button>
          <UiButton :variant="sourceMode ? 'primary' : 'quiet'" size="sm" @click="toggleSourceMode">
            <SquareCode class="h-3.5 w-3.5" />
            {{ sourceMode ? t("画布模式") : t("源码模式") }}
          </UiButton>
          <UiButton variant="ghost" size="sm" :disabled="!canUndo" @click="undo">{{ t("撤销") }}</UiButton>
          <UiButton variant="ghost" size="sm" :disabled="!canRedo" @click="redo">{{ t("重做") }}</UiButton>
          <button type="button" class="st-canvas-tool-btn st-canvas-tool-help" :title="t('规则语法速查')" :aria-label="t('规则语法速查')" @click="helpOpen = true">
            <Info class="h-4 w-4" />
          </button>
        </div>

        <div v-if="sourceMode" class="st-source-editor" @pointerdown.stop @wheel.stop>
          <pre ref="sourceGutterRef" class="st-source-gutter" aria-hidden="true">{{ sourceLineNumbers }}</pre>
          <textarea
            ref="sourceTextareaRef"
            class="st-source-input"
            :value="sourceText"
            spellcheck="false"
            wrap="off"
            :aria-label="t('分流规则')"
            :placeholder="t('每行一条规则，例如 DOMAIN-SUFFIX,example.com,节点选择')"
            @input="onSourceInput"
            @scroll="syncSourceScroll"
            @focus="onSourceFocus"
            @blur="onSourceBlur"
          ></textarea>
        </div>

        <div v-else ref="worldRef" class="st-canvas-world" :style="worldStyle">
          <svg class="st-canvas-edges" aria-hidden="true">
            <defs>
              <marker id="st-rule-canvas-arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto" markerUnits="userSpaceOnUse">
                <path d="M0,0 L8,4 L0,8 z" fill="var(--st-line-2)" />
              </marker>
            </defs>
            <template v-for="edge in canvasEdges" :key="edge.key">
              <path
                v-if="edge.draggable"
                class="st-canvas-edge-hit"
                :class="{ 'is-active': edgeDragState.active && edgeDragState.ruleId === edge.targetRuleId }"
                :d="edge.d"
                :stroke-width="24 / zoom"
                @pointerdown.stop="onEdgePointerDown(edge, $event)"
              />
              <path
                class="st-canvas-edge-line"
                :class="{ 'is-active': edgeDragState.active && edgeDragState.ruleId === edge.targetRuleId }"
                :d="edge.d"
                marker-end="url(#st-rule-canvas-arrow)"
              />
            </template>
          </svg>

          <button
            v-for="edge in draggableEdges"
            :key="`handle-${edge.key}`"
            type="button"
            class="st-canvas-edge-handle"
            :class="{ 'is-active': edgeDragState.active && edgeDragState.ruleId === edge.targetRuleId }"
            :style="{
              left: edge.handleX + 'px',
              top: edge.handleY + 'px',
              transform: `translate(-50%, -50%) scale(${1 / zoom})`,
            }"
            :title="t('拖动连线调整第 {index} 条规则顺序', { index: edgeTargetNumber(edge) })"
            :aria-label="t('拖动连线调整第 {index} 条规则顺序', { index: edgeTargetNumber(edge) })"
            @pointerdown.stop="onEdgePointerDown(edge, $event)"
            @click.prevent
            @contextmenu.prevent
          >
            <GripVertical class="h-3.5 w-3.5" />
          </button>

          <div class="st-canvas-entry-node" data-canvas-node>
            <span class="st-canvas-entry-icon" aria-hidden="true"><Target class="h-4 w-4" /></span>
            <div class="min-w-0">
              <strong>{{ t("流量进入") }}</strong>
              <span>{{ t("从上到下依次匹配，命中即停") }}</span>
            </div>
            <span class="st-canvas-entry-count">{{ t("{count} 条规则", { count: ruleEntries.length }) }}</span>
          </div>

          <article
            v-for="(rule, index) in ruleEntries"
            :key="rule.entry.id"
            :data-node-id="rule.entry.id"
            class="st-canvas-node"
            :class="[
              `is-${ruleFamily(rule.parsed.type)}`,
              {
                'is-selected': selectedRuleId === rule.entry.id,
                'is-context-target':
                  contextMenu.open && contextMenu.kind === 'rule' && contextMenu.ruleId === rule.entry.id,
                'is-terminal': isFallbackType(rule.parsed.type),
                'is-matched': matchedRuleId === rule.entry.id,
                'has-error': rule.errors.length > 0 || !rule.parsed.valid,
                'has-warning': rule.warnings.length > 0 && rule.errors.length === 0 && rule.parsed.valid,
                'is-dragging': draggingNodeId === rule.entry.id,
                'is-edge-moving': edgeDragState.active && edgeDragState.ruleId === rule.entry.id,
              },
            ]"
            :style="nodeStyle(rule.entry.id)"
            @pointerdown.stop="onNodePointerDown(rule.entry.id, $event)"
          >
            <div class="st-canvas-node-head">
              <span class="st-canvas-node-grip" aria-hidden="true"><GripVertical class="h-3.5 w-3.5" /></span>
              <span class="st-canvas-node-index">#{{ rule.ruleNumber }}</span>
              <span class="st-canvas-node-type" :title="rule.meta?.desc ?? rule.parsed.type">{{ rule.parsed.type || t("未知类型") }}</span>
              <span v-if="rule.meta" class="st-canvas-node-kind">{{ rule.meta.label }}</span>
              <span class="ml-auto flex shrink-0 items-center gap-1">
                <CircleAlert v-if="rule.errors.length > 0 || !rule.parsed.valid" class="st-canvas-node-flag is-error" :title="rule.parsed.error || issueTitle(rule)" />
                <CircleAlert v-else-if="rule.warnings.length > 0" class="st-canvas-node-flag is-warn" :title="issueTitle(rule)" />
                <CheckCircle2 v-if="matchedRuleId === rule.entry.id" class="st-canvas-node-flag is-ok" :title="t('命中测试命中此规则')" />
              </span>
            </div>
            <div class="st-canvas-node-body">
              <code>{{ nodePayload(rule) }}</code>
            </div>
            <div class="st-canvas-node-foot">
              <span class="st-canvas-node-target" :class="targetClass(rule.parsed.target)">
                <span class="st-canvas-node-arrow" aria-hidden="true">→</span>
                <span class="truncate">{{ rule.parsed.target || t("未设置策略") }}</span>
              </span>
              <span v-if="rule.parsed.options.includes('no-resolve')" class="st-canvas-node-option">no-resolve</span>
              <span class="st-canvas-node-actions">
                <button
                  type="button"
                  class="st-canvas-node-act"
                  :disabled="!canMoveRule(rule, -1)"
                  :title="t('上移')"
                  :aria-label="t('上移')"
                  @pointerdown.stop
                  @click.stop="moveRule(rule.entry.id, -1)"
                >
                  <ArrowUp class="h-3 w-3" />
                </button>
                <button
                  type="button"
                  class="st-canvas-node-act"
                  :disabled="!canMoveRule(rule, 1)"
                  :title="t('下移')"
                  :aria-label="t('下移')"
                  @pointerdown.stop
                  @click.stop="moveRule(rule.entry.id, 1)"
                >
                  <ArrowDown class="h-3 w-3" />
                </button>
              </span>
            </div>
          </article>

          <button
            v-if="fallbackGhost"
            type="button"
            class="st-canvas-ghost-node"
            :style="{ left: fallbackGhost.x + 'px', top: fallbackGhost.y + 'px' }"
            @pointerdown.stop
            @click.stop="openAddRule('MATCH')"
          >
            <Plus class="h-4 w-4" />
            <span>
              <strong>{{ t("缺少兜底规则") }}</strong>
              <small>{{ t("最后一条规则必须是 MATCH 或 FINAL，点击添加") }}</small>
            </span>
          </button>

          <div
            v-if="edgeDragState.indicator"
            class="st-canvas-drop-indicator"
            :style="{
              left: edgeDragState.indicator.x + 'px',
              top: edgeDragState.indicator.y + 'px',
              width: edgeDragState.indicator.w + 'px',
            }"
            aria-hidden="true"
          />
        </div>

        <div v-if="!sourceMode" class="st-canvas-hint">
          {{ t("拖动平移 · 滚轮缩放 · 拖线排序 · 右键菜单") }}
        </div>

        <div class="st-canvas-status" @pointerdown.stop @wheel.stop>
          <button
            type="button"
            class="st-canvas-status-btn"
            :class="validationClass"
            :disabled="!validation && !validationStale"
            @click="showIssues = !showIssues"
          >
            <CheckCircle2 v-if="validationClass === 'is-ok'" class="h-3.5 w-3.5" />
            <CircleAlert v-else-if="validationClass === 'is-error'" class="h-3.5 w-3.5" />
            <Info v-else class="h-3.5 w-3.5" />
            <span>{{ validationLabel }}</span>
            <span v-if="validationStale" class="st-canvas-stale">{{ t("内容已修改") }}</span>
          </button>
        </div>

        <div v-if="showIssues && validation" class="st-canvas-issues" @pointerdown.stop @wheel.stop>
          <header>
            <strong>{{ t("问题列表") }}</strong>
            <button type="button" class="st-canvas-issues-close" :aria-label="t('关闭')" @click="showIssues = false">
              <X class="h-3.5 w-3.5" />
            </button>
          </header>
          <p v-if="validationIssues.length === 0" class="st-canvas-issues-empty">{{ t("没有校验问题。") }}</p>
          <ul v-else>
            <li v-for="(issue, index) in validationIssues" :key="index">
              <button
                type="button"
                class="st-canvas-issue"
                :class="{ 'is-error': issue.severity === 'error', 'is-warning': issue.severity !== 'error' }"
                @click="locateIssue(issue)"
              >
                <CircleAlert class="h-3.5 w-3.5 shrink-0" />
                <span>{{ issue.message }}</span>
              </button>
            </li>
          </ul>
        </div>

        <aside v-if="inspectorOpen" class="st-rule-inspector" @pointerdown.stop @wheel.stop>
          <header class="st-inspector-head">
            <div class="min-w-0">
              <p class="st-inspector-kicker">
                {{
                  inspectorMode === "new-rule"
                    ? t("新建规则")
                    : inspectorMode === "rule"
                      ? t("编辑规则")
                      : inspectorMode === "group"
                        ? t("编辑策略组")
                        : t("编辑规则集")
                }}
              </p>
              <p v-if="inspectorMode === 'rule' && selectedRule" class="st-inspector-sub">
                {{ t("第 {count} 条 · 从上到下按顺序匹配", { count: selectedRule.ruleNumber }) }}
              </p>
              <p v-else-if="inspectorMode === 'new-rule'" class="st-inspector-sub">
                {{ t("新规则会插入到最终兜底规则之前") }}
              </p>
              <p v-else-if="inspectorMode === 'group'" class="st-inspector-sub">
                {{ t("修改后点击应用，画布中的规则目标会同步") }}
              </p>
              <p v-else class="st-inspector-sub">{{ t("规则集供 RULE-SET 类型规则引用") }}</p>
            </div>
            <button type="button" class="st-inspector-close" :aria-label="t('关闭属性面板')" @click="clearSelection">
              <X class="h-4 w-4" />
            </button>
          </header>

          <template v-if="inspectorMode === 'rule' || inspectorMode === 'new-rule'">
            <div v-if="inspectorMode === 'rule' && selectedRule" class="st-inspector-node-tools">
              <span class="st-inspector-line"><code>{{ selectedRule.entry.raw }}</code></span>
              <div class="flex shrink-0 items-center gap-1">
                <button
                  type="button"
                  class="st-mini-btn"
                  :disabled="!canMoveRule(selectedRule, -1)"
                  :title="t('上移规则')"
                  :aria-label="t('上移规则')"
                  @click="moveRule(selectedRule.entry.id, -1)"
                >
                  <ArrowUp class="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  class="st-mini-btn"
                  :disabled="!canMoveRule(selectedRule, 1)"
                  :title="t('下移规则')"
                  :aria-label="t('下移规则')"
                  @click="moveRule(selectedRule.entry.id, 1)"
                >
                  <ArrowDown class="h-3.5 w-3.5" />
                </button>
              </div>
            </div>

            <form class="st-inspector-form" @submit.prevent="applyRuleForm">
              <div>
                <label class="st-label">{{ t("匹配方式") }}</label>
                <UiSelect v-model="ruleForm.type" :options="ruleTypeOptions" :aria-label="t('匹配方式')" />
                <button type="button" class="st-type-toggle" @click="showAllTypes = !showAllTypes">
                  {{ showAllTypes ? t("收起不常用类型") : t("显示全部类型") }}
                </button>
              </div>
              <div v-if="currentMeta" class="st-rule-type-hint">
                <strong>{{ currentMeta.label }}</strong>
                <span>{{ currentMeta.desc }}</span>
                <code v-if="currentMeta.example">{{ t("示例：{example}", { example: currentMeta.example }) }}</code>
              </div>
              <div v-if="ruleNeedsPayload">
                <label class="st-label st-label--required">{{ t("匹配内容") }}</label>
                <el-input
                  v-model="ruleForm.payload"
                  class="mono"
                  :placeholder="currentMeta?.placeholder ? t('例如 {value}', { value: currentMeta.placeholder }) : t('填写域名、IP、端口或关键词')"
                  :aria-label="t('匹配内容')"
                  spellcheck="false"
                />
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("命中后交给") }}</label>
                <UiSelect
                  v-model="ruleForm.target"
                  :options="ruleFormTargetOptions"
                  :placeholder="t('选择策略或策略组')"
                  :aria-label="t('命中后交给')"
                />
                <div class="st-target-quick">
                  <button
                    v-for="target in ruleFormTargetChips"
                    :key="target"
                    type="button"
                    class="st-target-chip"
                    :class="[targetClass(target), { 'is-active': ruleForm.target === target }]"
                    @click="chooseTarget(target)"
                  >
                    {{ target }}
                  </button>
                </div>
                <p v-if="!ruleFormTargetDefined" class="st-field-warning" role="alert">
                  {{ t("策略「{target}」尚未在策略组中定义，请先在左侧策略组中添加，或选择内置策略。", { target: ruleForm.target.trim() }) }}
                </p>
              </div>
              <label v-if="ruleSupportsNoResolve" class="st-check-line">
                <input v-model="ruleForm.noResolve" type="checkbox" class="h-4 w-4 accent-[var(--st-brand)]" />
                <span>
                  <strong>{{ t("附加 no-resolve（不解析域名）") }}</strong>
                  <small>{{ t("仅按 IP 网段匹配，不额外做 DNS 解析，速度更快。") }}</small>
                </span>
              </label>
              <div class="st-rule-preview-box">
                <span class="st-preview-caption">{{ t("规则预览") }}</span>
                <code class="mono">{{ ruleFormPreviewLine }}</code>
                <p>{{ ruleFormSentence }}</p>
              </div>
              <p v-if="ruleFormError" class="st-field-error" role="alert">{{ ruleFormError }}</p>
              <div class="st-inspector-actions">
                <UiButton variant="primary" size="sm" class="flex-1 justify-center" @click="applyRuleForm">
                  <Check class="h-3.5 w-3.5" />
                  {{ addingRule ? t("添加规则") : t("应用修改") }}
                </UiButton>
                <UiButton
                  v-if="!addingRule"
                  variant="quiet"
                  size="sm"
                  :title="t('复制规则')"
                  :aria-label="t('复制规则')"
                  :disabled="Boolean(selectedRule && isFallbackType(selectedRule.parsed.type))"
                  @click="duplicateSelectedRule"
                >
                  <Copy class="h-3.5 w-3.5" />
                </UiButton>
                <UiButton
                  v-if="!addingRule"
                  variant="danger-quiet"
                  size="sm"
                  :title="t('删除规则')"
                  :aria-label="t('删除规则')"
                  @click="deleteSelectedRule"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </UiButton>
              </div>
            </form>
          </template>

          <form v-else-if="inspectorMode === 'group'" class="st-inspector-form" @submit.prevent="applyGroup">
            <div>
              <label class="st-label st-label--required">{{ t("策略组名称") }}</label>
              <el-input v-model="groupForm.name" maxlength="80" :placeholder="t('例如 🚀 节点选择')" :aria-label="t('策略组名称')" />
            </div>
            <div>
              <label class="st-label">{{ t("类型") }}</label>
              <UiSelect v-model="groupForm.kind" :options="GROUP_KIND_OPTIONS" :aria-label="t('类型')" />
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("成员 / 匹配规则") }}</label>
              <el-input
                v-model="groupForm.entriesText"
                type="textarea"
                :autosize="{ minRows: 4, maxRows: 10 }"
                :placeholder="t('每行一个，或使用反引号分隔：DIRECT、♻️ 自动选择、.*')"
                :aria-label="t('成员 / 匹配规则')"
                spellcheck="false"
              />
              <p class="st-hint">{{ t("与当前或其他策略组同名的成员会自动添加 [] 前缀，其余内容按正则表达式输出。") }}</p>
            </div>
            <template v-if="groupForm.kind !== 'select'">
              <div>
                <label class="st-label">{{ t("测速地址") }}</label>
                <el-input v-model="groupForm.url" class="mono" placeholder="http://www.gstatic.com/generate_204" :aria-label="t('测速地址')" />
              </div>
              <div>
                <label class="st-label">{{ t("测试间隔（秒）") }}</label>
                <el-input v-model.number="groupForm.interval" type="number" min="1" max="86400" :aria-label="t('测试间隔（秒）')" />
              </div>
              <div class="grid grid-cols-2 gap-2">
                <div>
                  <label class="st-label">{{ t("超时（秒）") }}</label>
                  <el-input v-model.number="groupForm.timeout" type="number" min="0" max="3600" :aria-label="t('超时（秒）')" />
                </div>
                <div>
                  <label class="st-label">{{ t("容差（毫秒）") }}</label>
                  <el-input v-model.number="groupForm.tolerance" type="number" min="0" max="100000" :aria-label="t('容差（毫秒）')" />
                </div>
              </div>
            </template>
            <p v-if="selectedGroupRefCount > 0" class="st-inspector-note">
              {{ t("该策略组正被 {count} 条规则使用，删除后这些规则需要重新选择目标。", { count: selectedGroupRefCount }) }}
            </p>
            <p v-if="groupFormError" class="st-field-error" role="alert">{{ groupFormError }}</p>
            <div class="st-inspector-actions">
              <UiButton variant="primary" size="sm" class="flex-1 justify-center" @click="applyGroup">
                <Check class="h-3.5 w-3.5" />
                {{ t("应用修改") }}
              </UiButton>
              <UiButton variant="danger-quiet" size="sm" :title="t('删除策略组')" :aria-label="t('删除策略组')" @click="deleteGroup">
                <Trash2 class="h-3.5 w-3.5" />
              </UiButton>
            </div>
          </form>

          <form v-else class="st-inspector-form" @submit.prevent="applyProvider">
            <div>
              <label class="st-label st-label--required">{{ t("规则集名称") }}</label>
              <el-input v-model="providerForm.name" maxlength="80" :placeholder="t('例如 ads')" :aria-label="t('规则集名称')" />
            </div>
            <div class="grid grid-cols-2 gap-2">
              <div>
                <label class="st-label">{{ t("行为") }}</label>
                <UiSelect v-model="providerForm.behavior" :options="BEHAVIOR_OPTIONS" :aria-label="t('行为')" />
              </div>
              <div>
                <label class="st-label">{{ t("格式") }}</label>
                <UiSelect v-model="providerForm.format" :options="FORMAT_OPTIONS" :aria-label="t('格式')" />
              </div>
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("规则集地址") }}</label>
              <el-input v-model="providerForm.url" class="mono" placeholder="https://example.com/ads.list" :aria-label="t('规则集地址')" />
            </div>
            <div>
              <label class="st-label">{{ t("更新间隔（秒）") }}</label>
              <el-input v-model.number="providerForm.interval" type="number" min="60" max="604800" :aria-label="t('更新间隔（秒）')" />
            </div>
            <p class="st-hint">{{ t("供 RULE-SET 规则引用外部规则集；INI 输出 clash-classic/domain/ipcidr 地址，Clash 导出不包含外部规则集 URL。") }}</p>
            <p v-if="providerFormError" class="st-field-error" role="alert">{{ providerFormError }}</p>
            <div class="st-inspector-actions">
              <UiButton variant="primary" size="sm" class="flex-1 justify-center" @click="applyProvider">
                <Check class="h-3.5 w-3.5" />
                {{ t("应用修改") }}
              </UiButton>
              <UiButton variant="danger-quiet" size="sm" :title="t('删除规则集')" :aria-label="t('删除规则集')" @click="deleteProvider">
                <Trash2 class="h-3.5 w-3.5" />
              </UiButton>
            </div>
          </form>
        </aside>
      </section>
    </div>

    <div
      v-if="contextMenu.open"
      ref="contextMenuRef"
      class="st-canvas-context-menu"
      role="menu"
      :aria-label="contextMenu.kind === 'rule' ? t('规则快捷菜单') : t('画布快捷菜单')"
      :style="{ left: contextMenu.x + 'px', top: contextMenu.y + 'px' }"
      @pointerdown.stop
      @contextmenu.prevent
      @keydown="onContextMenuKeydown"
    >
      <template v-for="item in contextMenuItems" :key="item.key">
        <div v-if="item.dividerBefore" class="st-context-menu-divider" role="separator" />
        <button
          type="button"
          class="st-context-menu-item"
          :class="{ 'is-danger': item.danger }"
          role="menuitem"
          :disabled="item.disabled"
          :title="item.label"
          @click="runContextMenuAction(item)"
        >
          <component :is="item.icon" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span class="st-context-menu-label">{{ item.label }}</span>
        </button>
      </template>
    </div>

    <UiDialog
      :open="helpOpen"
      :title="t('规则语法速查')"
      :description="t('规则按画布从上到下的顺序匹配，命中后停止；最后一条需要使用 MATCH 或 FINAL 兜底。')"
      size="xl"
      @update:open="(value) => !value && (helpOpen = false)"
    >
      <div class="st-help-groups">
        <section v-for="group in helpGroups" :key="group.label" class="st-help-group">
          <h4>{{ group.label }}</h4>
          <div class="st-help-rows">
            <div v-for="meta in group.items" :key="meta.type + meta.label" class="st-help-row">
              <div class="st-help-type">
                <code>{{ meta.type }}</code>
                <span>{{ meta.label }}</span>
              </div>
              <div class="st-help-desc">
                <p>{{ meta.desc }}</p>
                <code v-if="meta.example">{{ meta.example }}</code>
              </div>
            </div>
          </div>
        </section>
      </div>
      <template #footer>
        <UiButton variant="primary" size="sm" @click="helpOpen = false">{{ t("知道了") }}</UiButton>
      </template>
    </UiDialog>
  </div>
</template>

<style scoped>
.st-rule-canvas-editor {
  min-width: 0;
}
@media (min-width: 1024px) {
  .st-rule-canvas-editor {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    min-height: 0;
  }
  .st-rule-workbench {
    flex: 1 1 0;
    height: auto;
    min-height: 360px;
  }
}
.st-rule-workbench {
  position: relative;
  display: grid;
  grid-template-columns: 296px minmax(0, 1fr);
  height: clamp(560px, calc(100dvh - 250px), 820px);
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl, 12px);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}
.st-rule-sidebar {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}
.st-sidebar-tabs {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 4px;
  padding: 10px 10px 8px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}
.st-sidebar-tab {
  display: inline-flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-height: 46px;
  padding: 4px 2px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.15;
  text-align: center;
  white-space: normal;
  overflow-wrap: anywhere;
  cursor: pointer;
  transition:
    color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease);
}
.st-sidebar-tab:hover {
  color: var(--st-ink);
  background: var(--st-bg-soft);
}
.st-sidebar-tab.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-sidebar-scroll {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 12px;
  min-height: 0;
  padding: 12px;
  overflow-y: auto;
}
.st-guide-hero {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border: 1px solid var(--st-brand-line);
  border-radius: 12px;
  background: linear-gradient(160deg, color-mix(in srgb, var(--st-brand) 10%, var(--st-bg)) 0%, var(--st-bg) 100%);
}
.st-guide-icon {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 9px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-guide-hero h3 {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
}
.st-guide-hero p {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
}
.st-sidebar-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-sidebar-section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.st-sidebar-section-head h4 {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 12px;
  font-weight: 650;
}
.st-sidebar-section-head > span {
  color: var(--st-ink-3);
  font-size: 10px;
  white-space: nowrap;
}
.st-sidebar-note {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.55;
}
.st-preset-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-preset-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-preset-main {
  display: flex;
  align-items: flex-start;
  gap: 8px;
}
.st-preset-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-preset-main h5 {
  margin: 0;
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 650;
  line-height: 1.4;
}
.st-preset-main p {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.5;
}
.st-preset-preview {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  padding: 6px 7px;
  border-radius: 7px;
  background: var(--st-bg-soft);
}
.st-preset-preview code {
  display: -webkit-box;
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 9.5px;
  line-height: 1.45;
  word-break: break-all;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}
.st-preset-preview span {
  flex: none;
  color: var(--st-ink-3);
  font-size: 10px;
}
.st-help-card {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  color: var(--st-ink);
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease);
}
.st-help-card:hover {
  border-color: var(--st-brand-line);
}
.st-help-card-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-help-card strong {
  display: block;
  font-size: 11.5px;
  font-weight: 650;
}
.st-help-card small {
  display: block;
  margin-top: 2px;
  color: var(--st-ink-3);
  font-size: 10.5px;
}
.st-sidebar-empty {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  padding: 12px;
  border: 1px dashed var(--st-line-2);
  border-radius: 10px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.55;
}
.st-sidebar-empty strong {
  color: var(--st-ink);
  font-size: 12px;
}
.st-sidebar-empty p {
  margin: 0;
}
.st-resource-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.st-resource-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 8px 9px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease);
}
.st-resource-item:hover {
  border-color: var(--st-brand-line);
}
.st-resource-item.is-active {
  border-color: var(--st-brand);
  background: var(--st-brand-soft);
}
.st-resource-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}
.st-resource-icon--violet {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.st-resource-icon--teal {
  background: var(--st-teal-soft);
  color: var(--st-teal);
}
.st-resource-item > span:nth-child(2) {
  display: flex;
  flex-direction: column;
  min-width: 0;
}
.st-resource-name {
  overflow: hidden;
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 650;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-resource-meta {
  overflow: hidden;
  margin-top: 1px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-resource-item > svg {
  color: var(--st-ink-3);
}
.st-test-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.st-test-result {
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-rule-canvas-shell {
  position: relative;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background-color: var(--st-canvas);
  background-image: radial-gradient(color-mix(in srgb, var(--st-ink-3) 24%, transparent) 1px, transparent 1px);
  cursor: grab;
  touch-action: none;
  user-select: none;
}
.st-rule-canvas-shell.is-panning {
  cursor: grabbing;
}
.st-canvas-world {
  position: absolute;
  top: 0;
  left: 0;
  width: 0;
  height: 0;
  transform-origin: 0 0;
  will-change: transform;
}
.st-rule-canvas-shell.is-easing .st-canvas-world {
  transition: transform 0.22s var(--st-ease);
}
.st-canvas-edges {
  position: absolute;
  top: 0;
  left: 0;
  width: 1px;
  height: 1px;
  overflow: visible;
  pointer-events: none;
}
.st-canvas-edge-line {
  fill: none;
  stroke: var(--st-line-2);
  stroke-width: 2;
  stroke-linecap: round;
  opacity: 0.9;
  transition:
    stroke var(--st-t-fast) var(--st-ease),
    opacity var(--st-t-fast) var(--st-ease);
}
.st-canvas-edge-hit {
  fill: none;
  stroke: transparent;
  pointer-events: stroke;
  cursor: grab;
  touch-action: none;
}
.st-canvas-edge-hit:hover + .st-canvas-edge-line,
.st-canvas-edge-line.is-active {
  stroke: var(--st-brand);
  stroke-width: 2.5;
  opacity: 1;
}
.st-canvas-edge-hit.is-active {
  cursor: grabbing;
}
.st-canvas-edge-handle {
  position: absolute;
  z-index: 4;
  display: none;
  place-items: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg) 94%, transparent);
  color: var(--st-ink-2);
  box-shadow: var(--st-shadow-1);
  cursor: grab;
  touch-action: none;
}
.st-canvas-edge-handle.is-active {
  border-color: var(--st-brand);
  color: var(--st-brand-text);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.st-canvas-drop-indicator {
  position: absolute;
  z-index: 900;
  height: 4px;
  border-radius: 999px;
  background: var(--st-brand);
  box-shadow: 0 0 0 4px var(--st-brand-soft);
  pointer-events: none;
}
.st-canvas-drop-indicator::before,
.st-canvas-drop-indicator::after {
  content: "";
  position: absolute;
  top: 50%;
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--st-brand);
  transform: translateY(-50%);
}
.st-canvas-drop-indicator::before {
  left: -1px;
}
.st-canvas-drop-indicator::after {
  right: -1px;
}
.st-canvas-tool-btn.is-active {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-canvas-node.is-edge-moving {
  opacity: 0.55;
  outline: 2px dashed var(--st-brand);
  outline-offset: 2px;
}
.st-canvas-toolbar {
  position: absolute;
  top: 10px;
  left: 10px;
  z-index: 12;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  max-width: calc(100% - 20px);
  padding: 5px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-bg) 92%, transparent);
  box-shadow: var(--st-shadow-1);
  backdrop-filter: blur(8px);
}
.st-canvas-toolbar :deep(.el-button.st-btn) {
  min-height: 30px;
  height: 30px;
  padding: 0 9px;
  font-size: 11px;
}
.st-canvas-zoom {
  display: flex;
  align-items: center;
  gap: 1px;
  padding: 1px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
}
.st-canvas-tool-btn {
  display: grid;
  place-items: center;
  min-width: 28px;
  height: 28px;
  padding: 0 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
  transition:
    color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease);
}
.st-canvas-tool-btn:hover:not(:disabled) {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
.st-canvas-tool-btn:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
.st-canvas-tool-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}
.st-canvas-zoom-value {
  min-width: 46px;
  font-family: var(--st-font-mono);
}
.st-canvas-tool-help {
  border: 1px solid var(--st-line);
  background: var(--st-bg);
}
.st-canvas-entry-node {
  position: absolute;
  top: 0;
  left: 0;
  display: flex;
  align-items: center;
  gap: 9px;
  width: 304px;
  padding: 9px 11px;
  border: 1px solid var(--st-brand-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-brand) 9%, var(--st-bg));
  color: var(--st-ink);
  box-shadow: var(--st-shadow-1);
  user-select: none;
}
.st-canvas-entry-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: 9px;
  background: var(--st-brand);
  color: #fff;
}
.st-canvas-entry-node strong {
  display: block;
  font-size: 12px;
  font-weight: 650;
  line-height: 1.35;
}
.st-canvas-entry-node > div > span {
  display: block;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}
.st-canvas-entry-count {
  flex: none;
  margin-left: auto;
  padding: 2px 6px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10px;
  white-space: nowrap;
}
.st-canvas-node {
  position: absolute;
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 304px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
  cursor: grab;
  touch-action: none;
  user-select: none;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-canvas-node:hover {
  border-color: color-mix(in srgb, var(--st-brand) 45%, var(--st-line));
}
.st-canvas-node.is-selected {
  border-color: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft), var(--st-shadow-2);
}
.st-canvas-node.is-context-target {
  border-color: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft), var(--st-shadow-2);
}
.st-canvas-node.is-dragging {
  z-index: 5;
  cursor: grabbing;
  box-shadow: 0 14px 32px -14px rgba(15, 23, 42, 0.4);
}
.st-canvas-node.is-terminal {
  background: color-mix(in srgb, var(--st-brand) 5%, var(--st-bg));
}
.st-canvas-node.has-error {
  border-color: var(--st-danger);
}
.st-canvas-node.has-warning {
  border-color: var(--st-warn);
}
.st-canvas-node.is-matched {
  border-color: var(--st-ok);
  box-shadow: 0 0 0 3px var(--st-ok-soft), var(--st-shadow-2);
}
.st-canvas-node-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.st-canvas-node-grip {
  display: grid;
  flex: none;
  place-items: center;
  color: var(--st-ink-3);
  opacity: 0.65;
}
.st-canvas-node-index {
  flex: none;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10.5px;
  font-weight: 700;
}
.st-canvas-node-type {
  flex: none;
  max-width: 142px;
  padding: 2px 6px;
  overflow: hidden;
  border-radius: 6px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 700;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-canvas-node.is-ip .st-canvas-node-type {
  background: var(--st-teal-soft);
  color: var(--st-teal);
}
.st-canvas-node.is-app .st-canvas-node-type {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-canvas-node.is-ruleset .st-canvas-node-type {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.st-canvas-node.is-logic .st-canvas-node-type {
  background: var(--st-cyan-soft);
  color: var(--st-cyan);
}
.st-canvas-node.is-final .st-canvas-node-type {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-canvas-node-kind {
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 10.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-canvas-node-flag {
  flex: none;
  width: 14px;
  height: 14px;
}
.st-canvas-node-flag.is-error {
  color: var(--st-danger);
}
.st-canvas-node-flag.is-warn {
  color: var(--st-warn);
}
.st-canvas-node-flag.is-ok {
  color: var(--st-ok);
}
.st-canvas-node-body code {
  display: -webkit-box;
  overflow: hidden;
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.45;
  word-break: break-all;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}
.st-canvas-node-foot {
  display: flex;
  align-items: center;
  gap: 6px;
  padding-top: 8px;
  border-top: 1px dashed var(--st-line);
}
.st-canvas-node-target {
  display: inline-flex;
  flex: 0 1 auto;
  align-items: center;
  gap: 4px;
  min-width: 0;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
}
.st-canvas-node-target.is-direct {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-canvas-node-target.is-reject {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-canvas-node-target.is-pass {
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}
.st-canvas-node-arrow {
  flex: none;
  opacity: 0.75;
}
.st-canvas-node-option {
  flex: none;
  padding: 1px 5px;
  border: 1px solid var(--st-line);
  border-radius: 5px;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 9.5px;
}
.st-canvas-node-actions {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 2px;
  margin-left: auto;
  opacity: 0;
  transition: opacity var(--st-t-fast) var(--st-ease);
}
.st-canvas-node:hover .st-canvas-node-actions,
.st-canvas-node.is-selected .st-canvas-node-actions {
  opacity: 1;
}
.st-canvas-node-act {
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  cursor: pointer;
}
.st-canvas-node-act:hover:not(:disabled) {
  border-color: var(--st-brand);
  color: var(--st-brand-text);
}
.st-canvas-node-act:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}
.st-canvas-ghost-node {
  position: absolute;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 9px;
  width: 304px;
  padding: 14px;
  border: 1.5px dashed color-mix(in srgb, var(--st-warn) 55%, var(--st-line));
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg));
  color: var(--st-warn);
  text-align: left;
  box-shadow: var(--st-shadow-1);
  cursor: pointer;
  user-select: none;
}
.st-canvas-ghost-node strong {
  display: block;
  font-size: 12px;
  font-weight: 650;
}
.st-canvas-ghost-node small {
  display: block;
  margin-top: 2px;
  color: var(--st-ink-3);
  font-size: 10.5px;
}
.st-canvas-hint {
  position: absolute;
  bottom: 52px;
  left: 12px;
  z-index: 9;
  max-width: min(280px, calc(100% - 24px));
  padding: 5px 10px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-bg) 88%, transparent);
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.45;
  pointer-events: none;
}
.st-canvas-status {
  position: absolute;
  bottom: 12px;
  left: 12px;
  z-index: 11;
}
.st-canvas-status-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 32px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg) 94%, transparent);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
  box-shadow: var(--st-shadow-1);
  cursor: pointer;
}
.st-canvas-status-btn.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 38%, var(--st-line));
  color: var(--st-ok);
}
.st-canvas-status-btn.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 42%, var(--st-line));
  color: var(--st-warn);
}
.st-canvas-status-btn.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 42%, var(--st-line));
  color: var(--st-danger);
}
.st-canvas-status-btn:disabled {
  opacity: 0.8;
  cursor: default;
}
.st-canvas-stale {
  padding-left: 6px;
  border-left: 1px solid var(--st-line);
  color: var(--st-warn);
  font-size: 10px;
}
.st-canvas-issues {
  position: absolute;
  bottom: 52px;
  left: 12px;
  z-index: 20;
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: min(380px, calc(100% - 24px));
  max-height: min(48%, 330px);
  padding: 10px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-3);
}
.st-canvas-issues header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.st-canvas-issues header strong {
  font-size: 12px;
  font-weight: 650;
  color: var(--st-ink);
}
.st-canvas-issues-close {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
}
.st-canvas-issues-close:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
.st-canvas-issues ul {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
  padding: 0;
  overflow-y: auto;
  list-style: none;
}
.st-canvas-issues-empty {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
}
.st-canvas-issue {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  width: 100%;
  padding: 7px 8px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: var(--st-bg-soft);
  font-size: 11.5px;
  line-height: 1.5;
  text-align: left;
  cursor: pointer;
}
.st-canvas-issue.is-error {
  color: var(--st-danger);
}
.st-canvas-issue.is-warning {
  color: var(--st-warn);
}
.st-canvas-issue:hover {
  border-color: var(--st-line-2);
}
.st-source-editor {
  position: absolute;
  top: 58px;
  right: 10px;
  bottom: 54px;
  left: 10px;
  z-index: 13;
  display: flex;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}
.st-source-gutter,
.st-source-input {
  margin: 0;
  font-family: "JetBrains Mono Variable", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  line-height: 1.7;
  white-space: pre;
  tab-size: 2;
}
.st-source-gutter {
  flex: 0 0 auto;
  min-width: 44px;
  padding: 12px 8px;
  overflow: hidden;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  text-align: right;
  user-select: none;
}
.st-source-input {
  flex: 1 1 auto;
  width: 100%;
  min-width: 0;
  padding: 12px 14px;
  overflow: auto;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--st-ink);
  resize: none;
  user-select: text;
}
.st-source-input:focus-visible {
  box-shadow: inset 0 0 0 2px var(--st-brand);
}
.st-rule-inspector {
  position: absolute;
  top: 10px;
  right: 10px;
  bottom: 10px;
  z-index: 24;
  display: flex;
  flex-direction: column;
  width: min(340px, calc(100% - 20px));
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-3);
  cursor: default;
}
.st-inspector-head {
  display: flex;
  flex: none;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  padding: 12px 12px 10px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}
.st-inspector-kicker {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13px;
  font-weight: 650;
}
.st-inspector-sub {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.st-inspector-close {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
}
.st-inspector-close:hover {
  background: var(--st-bg);
  color: var(--st-ink);
}
.st-inspector-node-tools {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}
.st-inspector-line {
  min-width: 0;
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 10.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-inspector-line code {
  font-family: var(--st-font-mono);
}
.st-inspector-form {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 12px;
  min-height: 0;
  padding: 12px;
  overflow-y: auto;
}
.st-rule-type-hint {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-rule-type-hint strong {
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 650;
}
.st-rule-type-hint span {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
}
.st-rule-type-hint code {
  color: var(--st-brand-text);
  font-family: var(--st-font-mono);
  font-size: 10.5px;
  word-break: break-all;
}
.st-type-toggle {
  margin-top: 5px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  cursor: pointer;
}
.st-type-toggle:hover {
  text-decoration: underline;
}
.st-target-quick {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 6px;
}
.st-target-chip {
  max-width: 100%;
  padding: 2px 7px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 10.5px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
  cursor: pointer;
}
.st-target-chip:hover {
  border-color: var(--st-brand-line);
}
.st-target-chip.is-active {
  border-color: var(--st-brand);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-field-warning {
  margin: 5px 0 0;
  color: var(--st-warn);
  font-size: 10.5px;
  line-height: 1.45;
}
.st-check-line {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  cursor: pointer;
}
.st-check-line input {
  flex: none;
  margin-top: 2px;
}
.st-check-line strong {
  display: block;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 600;
}
.st-check-line small {
  display: block;
  margin-top: 2px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.45;
}
.st-rule-preview-box {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 9px 10px;
  border: 1px dashed var(--st-line-2);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-preview-caption {
  color: var(--st-ink-3);
  font-size: 10px;
  font-weight: 650;
  letter-spacing: 0.04em;
  text-transform: uppercase;
}
.st-rule-preview-box code {
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11px;
  line-height: 1.5;
  word-break: break-all;
}
.st-rule-preview-box p {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
}
.st-inspector-note {
  margin: 0;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
  font-size: 10.5px;
  line-height: 1.5;
}
.st-inspector-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  padding-top: 2px;
}
.st-mini-btn {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  cursor: pointer;
}
.st-mini-btn:hover:not(:disabled) {
  border-color: var(--st-brand);
  color: var(--st-brand-text);
}
.st-mini-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}
.st-help-groups {
  display: flex;
  flex-direction: column;
  gap: 14px;
  max-height: 60vh;
  padding-right: 4px;
  overflow-y: auto;
}
.st-help-group h4 {
  margin: 0 0 6px;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 650;
}
.st-help-rows {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.st-help-row {
  display: grid;
  grid-template-columns: minmax(150px, 0.8fr) minmax(0, 1.4fr);
  gap: 10px;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
}
.st-help-type {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.st-help-type code {
  color: var(--st-brand-text);
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 650;
  word-break: break-all;
}
.st-help-type span {
  color: var(--st-ink-2);
  font-size: 11px;
}
.st-help-desc p {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.5;
}
.st-help-desc code {
  display: block;
  margin-top: 3px;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10px;
  word-break: break-all;
}
@media (hover: none) {
  .st-canvas-node-actions {
    opacity: 0.8;
  }
}
@media (max-width: 1023px) {
  .st-rule-workbench {
    display: flex;
    flex-direction: column;
    height: auto;
  }
  .st-rule-sidebar {
    max-height: 360px;
    border-right: 0;
    border-bottom: 1px solid var(--st-line);
  }
  .st-sidebar-scroll {
    max-height: 296px;
  }
  .st-rule-canvas-shell {
    height: clamp(480px, 64dvh, 720px);
  }
}
@media (max-width: 639px) {
  .st-sidebar-tabs {
    padding: 8px 8px 6px;
  }
  .st-sidebar-tab {
    min-height: 42px;
    gap: 2px;
    padding: 3px 2px;
    font-size: 10.5px;
  }
  .st-rule-sidebar {
    max-height: 262px;
  }
  .st-sidebar-scroll {
    max-height: 198px;
    padding: 10px;
  }
  .st-rule-canvas-shell {
    height: clamp(500px, 66dvh, 680px);
  }
  .st-canvas-toolbar {
    top: 8px;
    left: 8px;
    gap: 4px;
    max-width: calc(100% - 16px);
    padding: 4px;
  }
  .st-canvas-toolbar :deep(.el-button.st-btn) {
    min-height: 34px;
    height: 34px;
  }
  .st-canvas-hint {
    display: none;
  }
  .st-rule-inspector {
    position: fixed;
    top: auto;
    right: 8px;
    bottom: 8px;
    left: 8px;
    z-index: 70;
    width: auto;
    max-height: min(72dvh, 600px);
  }
  .st-inspector-close,
  .st-mini-btn {
    width: 34px;
    height: 34px;
  }
  .st-target-quick {
    gap: 6px;
    margin-top: 8px;
  }
  .st-target-chip {
    display: inline-flex;
    align-items: center;
    min-height: 34px;
    padding: 4px 10px;
    font-size: 11px;
  }
  .st-type-toggle {
    min-height: 32px;
    margin-top: 2px;
    padding: 4px 0;
  }
  .st-canvas-status {
    bottom: 8px;
    left: 8px;
  }
  .st-canvas-issues {
    bottom: 48px;
    left: 8px;
    width: calc(100% - 16px);
  }
  .st-source-editor {
    top: 56px;
    right: 8px;
    bottom: 50px;
    left: 8px;
  }
  .st-help-row {
    grid-template-columns: 1fr;
    gap: 4px;
  }
}

/* 右键 / 长按快捷菜单 */
.st-rule-canvas-shell,
.st-canvas-node {
  -webkit-touch-callout: none;
}
.st-canvas-node {
  touch-action: none;
}
.st-touch-tip {
  display: none;
  margin: 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.5;
}
.st-canvas-context-menu {
  position: fixed;
  z-index: 1600;
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 208px;
  max-width: min(300px, calc(100vw - 16px));
  max-height: calc(100dvh - 16px);
  padding: 6px;
  overflow-y: auto;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-bg) 96%, transparent);
  box-shadow: var(--st-shadow-3);
  -webkit-backdrop-filter: blur(10px);
  backdrop-filter: blur(10px);
  animation: st-context-menu-in 0.12s ease-out;
}
@keyframes st-context-menu-in {
  from {
    opacity: 0;
    transform: translateY(-3px) scale(0.98);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
.st-context-menu-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: 32px;
  padding: 0 9px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 550;
  text-align: left;
  cursor: pointer;
  transition:
    background var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-context-menu-item:hover:not(:disabled),
.st-context-menu-item:focus-visible {
  outline: none;
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
.st-context-menu-item:focus-visible {
  box-shadow: inset 0 0 0 2px var(--st-brand);
}
.st-context-menu-item.is-danger {
  color: var(--st-danger);
}
.st-context-menu-item.is-danger:hover:not(:disabled),
.st-context-menu-item.is-danger:focus-visible {
  background: color-mix(in srgb, var(--st-danger) 10%, transparent);
  color: var(--st-danger);
}
.st-context-menu-item:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}
.st-context-menu-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-context-menu-divider {
  height: 1px;
  margin: 4px 2px;
  background: var(--st-line);
}
@media (hover: none) and (pointer: coarse) {
  .st-touch-tip {
    display: block;
  }
}
@media (max-width: 639px), (hover: none) and (pointer: coarse) {
  .st-canvas-context-menu {
    min-width: 224px;
    max-width: min(300px, calc(100vw - 16px));
    padding: 7px;
    border-radius: 14px;
  }
  .st-context-menu-item {
    min-height: 40px;
    padding: 0 10px;
    font-size: 12.5px;
  }
}
@media (prefers-reduced-motion: reduce) {
  .st-canvas-context-menu {
    animation: none;
  }
}

/* 桌面端画布填满主内容区剩余高度；全屏时占据整个视口 */
@media (min-width: 1024px) {
  .st-rule-workbench {
    flex: 1 1 0;
    height: auto;
    min-height: 360px;
  }
}
@media (hover: none) and (pointer: coarse) {
  .st-canvas-edge-handle {
    display: grid;
  }
}
.st-rule-canvas-editor.is-fullscreen {
  position: fixed;
  inset: 0;
  z-index: 1500;
  display: flex;
  flex-direction: column;
  min-height: 0;
  padding: env(safe-area-inset-top, 0px) env(safe-area-inset-right, 0px) env(safe-area-inset-bottom, 0px) env(safe-area-inset-left, 0px);
  overflow: hidden;
  background: var(--st-canvas);
}
.st-rule-canvas-editor.is-fullscreen .st-rule-workbench {
  flex: 1 1 0;
  width: 100%;
  height: 100%;
  min-height: 0;
  border: 0;
  border-radius: 0;
  box-shadow: none;
}
@media (max-width: 1023px) {
  .st-rule-canvas-editor.is-fullscreen .st-rule-sidebar {
    max-height: min(300px, 36dvh);
  }
  .st-rule-canvas-editor.is-fullscreen .st-sidebar-scroll {
    max-height: min(236px, 28dvh);
  }
  .st-rule-canvas-editor.is-fullscreen .st-rule-canvas-shell {
    flex: 1 1 0;
    height: auto;
    min-height: 0;
  }
}
@media (max-width: 639px) {
  .st-rule-canvas-editor.is-fullscreen .st-rule-sidebar {
    max-height: min(262px, 34dvh);
  }
  .st-rule-canvas-editor.is-fullscreen .st-sidebar-scroll {
    max-height: min(198px, 24dvh);
  }
}

</style>
