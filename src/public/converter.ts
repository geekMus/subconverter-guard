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

export interface TargetOption {
  key: string;
  label: string;
  target: string;
  ver?: string;
}

export const TARGET_OPTIONS: TargetOption[] = [
  {
    key: "auto",
    get label() {
      return t("自动判断客户端");
    },
    target: "auto",
  },
  { key: "clash", label: "Clash / Mihomo", target: "clash" },
  { key: "clashr", label: "ClashR", target: "clashr" },
  { key: "singbox", label: "Sing-Box", target: "singbox" },
  { key: "v2ray", label: "V2Ray", target: "v2ray" },
  { key: "surge5", label: "Surge 5", target: "surge", ver: "5" },
  { key: "surge4", label: "Surge 4", target: "surge", ver: "4" },
  { key: "surge3", label: "Surge 3", target: "surge", ver: "3" },
  { key: "trojan", label: "Trojan", target: "trojan" },
  { key: "ssr", label: "ShadowsocksR", target: "ssr" },
  {
    key: "mixed",
    get label() {
      return t("混合订阅（mixed）");
    },
    target: "mixed",
  },
  { key: "surfboard", label: "Surfboard", target: "surfboard" },
  { key: "quan", label: "Quantumult", target: "quan" },
  { key: "quanx", label: "Quantumult X", target: "quanx" },
  { key: "loon", label: "Loon", target: "loon" },
  { key: "mellow", label: "Mellow", target: "mellow" },
  { key: "ss", label: "Shadowsocks (SIP002)", target: "ss" },
  { key: "sssub", label: "Shadowsocks Android (SIP008)", target: "sssub" },
  { key: "ssd", label: "ShadowsocksD", target: "ssd" },
];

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
  const option =
    targetRaw === "surge" && ver
      ? candidates.find((item) => item.ver === ver) ?? first
      : first;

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
