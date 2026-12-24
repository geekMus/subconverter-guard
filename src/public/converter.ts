import { t } from "@shared/i18n";
export interface ConverterForm {
  sourceSubUrl: string;
  targetKey: string;
  remoteConfig: string;
  includeRemarks: string;
  excludeRemarks: string;
  filename: string;
  rename: string;
  devid: string;
  interval: string;
  emoji: boolean;
  insert: boolean;
  nodeList: boolean;
  udp: boolean;
  xudp: boolean;
  tfo: boolean;
  sort: boolean;
  expand: boolean;
  scv: boolean;
  fdn: boolean;
  appendType: boolean;
  tls13: boolean;
  newName: boolean;
  surgeDoh: boolean;
  clashDoh: boolean;
  singboxIpv6: boolean;
}

export type TargetGroupKey = "auto" | "popular" | "legacy" | "format";

export interface TargetOption {
  key: string;
  label: string;
  target: string;
  ver?: string;
  /** 其他指向同一选项的 ver 值（如 Surge 6 沿用 ver=5 的输出格式）。 */
  altVers?: string[];
  group: TargetGroupKey;
}

export const TARGET_OPTIONS: TargetOption[] = [
  {
    key: "auto",
    get label() {
      return t("自动判断客户端");
    },
    target: "auto",
    group: "auto",
  },
  { key: "clash", label: "Clash / Mihomo / Verge / Stash", target: "clash", group: "popular" },
  { key: "singbox", label: "Sing-Box / Hiddify / Karing", target: "singbox", group: "popular" },
  {
    key: "mixed",
    get label() {
      return t("Shadowrocket（小火箭）/ 混合订阅");
    },
    target: "mixed",
    group: "popular",
  },
  { key: "v2ray", label: "V2Ray / v2rayN / v2rayNG", target: "v2ray", group: "popular" },
  { key: "surge5", label: "Surge 5 / 6", target: "surge", ver: "5", altVers: ["6"], group: "popular" },
  { key: "loon", label: "Loon", target: "loon", group: "popular" },
  { key: "quanx", label: "Quantumult X", target: "quanx", group: "popular" },
  { key: "surfboard", label: "Surfboard", target: "surfboard", group: "popular" },
  {
    key: "surge4",
    get label() {
      return t("Surge 4（旧版）");
    },
    target: "surge",
    ver: "4",
    group: "legacy",
  },
  {
    key: "surge3",
    get label() {
      return t("Surge 3（旧版）");
    },
    target: "surge",
    ver: "3",
    group: "legacy",
  },
  {
    key: "quan",
    get label() {
      return t("Quantumult（旧版）");
    },
    target: "quan",
    group: "legacy",
  },
  {
    key: "clashr",
    get label() {
      return t("ClashR（旧版）");
    },
    target: "clashr",
    group: "legacy",
  },
  {
    key: "mellow",
    get label() {
      return t("Mellow（旧版）");
    },
    target: "mellow",
    group: "legacy",
  },
  {
    key: "surge2",
    get label() {
      return t("Surge 2（旧版）");
    },
    target: "surge",
    ver: "2",
    group: "legacy",
  },
  { key: "ss", label: "Shadowsocks (SIP002)", target: "ss", group: "format" },
  { key: "sssub", label: "Shadowsocks Android (SIP008)", target: "sssub", group: "format" },
  { key: "ssr", label: "ShadowsocksR", target: "ssr", group: "format" },
  { key: "ssd", label: "ShadowsocksD", target: "ssd", group: "format" },
  { key: "trojan", label: "Trojan", target: "trojan", group: "format" },
];

export interface TargetOptionGroup {
  key: TargetGroupKey;
  label: string;
  options: TargetOption[];
}

/** 将生成类型按定位分组，供公开页下拉分组展示；同 target 的客户端已合并到同一项。 */
export function targetOptionGroups(): TargetOptionGroup[] {
  const groups: TargetOptionGroup[] = [
    { key: "auto", label: t("自动判断"), options: [] },
    { key: "popular", label: t("主流客户端"), options: [] },
    { key: "legacy", label: t("其他客户端"), options: [] },
    { key: "format", label: t("节点链接格式"), options: [] },
  ];
  for (const option of TARGET_OPTIONS) {
    const group = groups.find((item) => item.key === option.group);
    if (group) group.options.push(option);
  }
  return groups.filter((group) => group.options.length > 0);
}

/** 显示最终写入 /sub 的真实参数，便于核对客户端与 target 的对应关系。 */
export function targetParamLabel(option: TargetOption): string {
  return option.ver ? `target=${option.target}&ver=${option.ver}` : `target=${option.target}`;
}

export function createDefaultForm(): ConverterForm {
  return {
    sourceSubUrl: "",
    targetKey: "auto",
    remoteConfig: "",
    includeRemarks: "",
    excludeRemarks: "",
    filename: "",
    rename: "",
    devid: "",
    interval: "",
    emoji: true,
    insert: false,
    nodeList: false,
    udp: false,
    xudp: false,
    tfo: false,
    sort: false,
    expand: true,
    scv: false,
    fdn: false,
    appendType: false,
    tls13: false,
    newName: true,
    surgeDoh: false,
    clashDoh: false,
    singboxIpv6: false,
  };
}

export function targetOptionByKey(key: string): TargetOption {
  return TARGET_OPTIONS.find((option) => option.key === key) ?? TARGET_OPTIONS[0]!;
}

export type FormErrors = Partial<Record<"sourceSubUrl" | "targetKey" | "interval" | "remoteConfig", string>>;

export function validateConverterForm(form: ConverterForm): FormErrors {
  const errors: FormErrors = {};
  if (!form.sourceSubUrl.trim()) {
    errors.sourceSubUrl = t("请填写订阅链接或单节点链接");
  }
  if (!form.targetKey) {
    errors.targetKey = t("请选择生成类型");
  }
  const interval = form.interval.trim();
  if (interval && (!/^[1-9]\d*$/.test(interval) || Number(interval) > 3650)) {
    errors.interval = t("更新间隔需为 1–3650 的整数天数");
  }
  return errors;
}

export function sourceUrlsForForm(raw: string): string {
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .join("|");
}

/** Build a same-site /sub?... link; the backend is always the current gateway. */
export function buildSubPath(form: ConverterForm): string {
  const option = targetOptionByKey(form.targetKey);
  const params: Array<[string, string]> = [["target", option.target]];
  if (option.ver) params.push(["ver", option.ver]);
  params.push(["url", sourceUrlsForForm(form.sourceSubUrl)]);

  const config = (form.remoteConfig ?? "").trim();
  if (config) params.push(["config", config]);
  if (form.excludeRemarks.trim()) params.push(["exclude", form.excludeRemarks.trim()]);
  if (form.includeRemarks.trim()) params.push(["include", form.includeRemarks.trim()]);
  if (form.filename.trim()) params.push(["filename", form.filename.trim()]);
  if (form.rename.trim()) params.push(["rename", form.rename.trim()]);
  if (form.devid.trim()) params.push(["dev_id", form.devid.trim()]);
  if (form.interval.trim()) {
    params.push(["interval", String(Number(form.interval.trim()) * 86400)]);
  }

  params.push(["insert", String(form.insert)]);
  params.push(["emoji", String(form.emoji)]);
  params.push(["list", String(form.nodeList)]);
  params.push(["xudp", String(form.xudp)]);
  params.push(["udp", String(form.udp)]);
  params.push(["tfo", String(form.tfo)]);
  params.push(["expand", String(form.expand)]);
  params.push(["scv", String(form.scv)]);
  params.push(["fdn", String(form.fdn)]);
  if (form.appendType) params.push(["append_type", "true"]);
  if (form.tls13) params.push(["tls13", "true"]);
  if (form.sort) params.push(["sort", "true"]);

  const isClash = option.target === "clash" || option.target === "clashr";
  if (isClash) {
    params.push(["new_name", String(form.newName)]);
    if (form.clashDoh) params.push(["clash.doh", "true"]);
  }
  if (option.target === "surge" && form.surgeDoh) {
    params.push(["surge.doh", "true"]);
  }
  if (option.target === "singbox" && form.singboxIpv6) {
    params.push(["singbox.ipv6", "1"]);
  }

  const query = params
    .map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(value)}`)
    .join("&");
  return `/sub?${query}`;
}

function readBool(params: URLSearchParams, key: string, fallback: boolean): boolean {
  const raw = params.get(key);
  if (raw === null) return fallback;
  const value = raw.trim().toLowerCase();
  if (value === "true" || value === "1") return true;
  if (value === "false" || value === "0") return false;
  return fallback;
}

/** Parse a /sub?... long link client-side. Short links are intentionally not resolved. */
export function parseSubPath(raw: string): ConverterForm {
  const trimmed = raw.trim();
  if (!trimmed) throw new Error(t("请粘贴订阅转换链接"));
  let parsed: URL;
  try {
    parsed = new URL(trimmed, "http://subgate.local");
  } catch {
    throw new Error(t("链接格式不正确，请粘贴完整的 /sub?... 链接"));
  }
  if (parsed.pathname.startsWith("/d/")) {
    throw new Error(t("为保护订阅地址隐私，公开页不会解析短链背后的原始地址，请粘贴完整的 /sub?... 链接。"));
  }
  if (parsed.pathname !== "/sub") {
    throw new Error(t("请输入 /sub?... 格式的转换链接"));
  }

  const params = parsed.searchParams;
  const targetRaw = (params.get("target") ?? "").trim().toLowerCase();
  if (!targetRaw) throw new Error(t("链接缺少 target 参数"));
  const candidates = TARGET_OPTIONS.filter((option) => option.target === targetRaw);
  const first = candidates[0];
  if (!first) throw new Error(t("暂不支持解析该生成类型：{target}", { target: targetRaw }));
  const ver = (params.get("ver") ?? "").trim();
  let option = first;
  if (targetRaw === "surge") {
    const matched = ver
      ? candidates.find((item) => item.ver === ver || item.altVers?.includes(ver))
      : candidates.find((item) => item.ver === "3");
    option = matched ?? first;
  }

  const urlValue = params.get("url");
  if (!urlValue || !urlValue.trim()) throw new Error(t("链接缺少 url 参数"));

  const form = createDefaultForm();
  form.targetKey = option.key;
  form.sourceSubUrl = urlValue
    .split("|")
    .map((part) => part.trim())
    .filter(Boolean)
    .join("\n");
  form.remoteConfig = params.get("config")?.trim() ?? "";
  form.excludeRemarks = params.get("exclude")?.trim() ?? "";
  form.includeRemarks = params.get("include")?.trim() ?? "";
  form.filename = params.get("filename")?.trim() ?? "";
  form.rename = params.get("rename")?.trim() ?? "";
  form.devid = params.get("dev_id")?.trim() ?? "";
  const intervalSec = Number(params.get("interval") ?? "");
  if (Number.isFinite(intervalSec) && intervalSec > 0) {
    form.interval = String(Math.ceil(intervalSec / 86400));
  }
  form.emoji = readBool(params, "emoji", form.emoji);
  form.insert = readBool(params, "insert", form.insert);
  form.nodeList = readBool(params, "list", form.nodeList);
  form.xudp = readBool(params, "xudp", form.xudp);
  form.udp = readBool(params, "udp", form.udp);
  form.tfo = readBool(params, "tfo", form.tfo);
  form.expand = readBool(params, "expand", form.expand);
  form.scv = readBool(params, "scv", form.scv);
  form.fdn = readBool(params, "fdn", form.fdn);
  form.appendType = readBool(params, "append_type", form.appendType);
  form.tls13 = readBool(params, "tls13", form.tls13);
  form.sort = readBool(params, "sort", form.sort);
  form.newName = readBool(params, "new_name", form.newName);
  form.clashDoh = readBool(params, "clash.doh", form.clashDoh);
  form.surgeDoh = readBool(params, "surge.doh", form.surgeDoh);
  form.singboxIpv6 =
    params.get("singbox.ipv6") === "1" || readBool(params, "singbox.ipv6", form.singboxIpv6);
  return form;
}
