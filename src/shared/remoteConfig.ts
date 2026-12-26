import type { RemoteConfigTag } from "./types";

export const REMOTE_CONFIG_MAX_TAGS = 4;
export const REMOTE_CONFIG_TAG_TEXT_MAX = 16;
export const REMOTE_CONFIG_TAG_PALETTE_MAX = 12;
export const DEFAULT_REMOTE_CONFIG_TAG_PALETTE = [
  "#2563eb",
  "#0d9488",
  "#16a34a",
  "#d97706",
  "#dc2626",
  "#7c3aed",
  "#db2777",
  "#64748b",
] as const;

export function normalizeHexColor(input: string): string | null {
  const raw = String(input ?? "").trim();
  if (!raw.startsWith("#")) return null;
  const hex = raw.slice(1);
  if (/^[0-9a-fA-F]{3}$/.test(hex)) {
    return `#${hex
      .split("")
      .map((ch) => ch + ch)
      .join("")
      .toLowerCase()}`;
  }
  if (/^[0-9a-fA-F]{6}$/.test(hex)) return `#${hex.toLowerCase()}`;
  return null;
}

function relativeLuminance(hex: string): number {
  const channel = (offset: number) => {
    const value = parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

function contrastRatio(a: number, b: number): number {
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

/** Choose a readable text color (white or dark) for a tag swatch. */
export function tagTextColor(color: string): string {
  const normalized = normalizeHexColor(color) ?? "#2563eb";
  const background = relativeLuminance(normalized);
  const dark = relativeLuminance("#111827");
  return contrastRatio(background, 1) >= contrastRatio(background, dark) ? "#ffffff" : "#111827";
}

function parseHexRgb(hex: string): [number, number, number] {
  return [
    parseInt(hex.slice(1, 3), 16),
    parseInt(hex.slice(3, 5), 16),
    parseInt(hex.slice(5, 7), 16),
  ];
}

function rgbToHex(red: number, green: number, blue: number): string {
  const channel = (value: number) => value.toString(16).padStart(2, "0");
  return "#" + channel(red) + channel(green) + channel(blue);
}

/**
 * Tags always use white text so the same label looks identical on every color.
 * Very light custom colors are darkened just enough to keep white readable.
 */
function tagBackgroundForWhiteText(color: string): string {
  const normalized = normalizeHexColor(color) ?? "#2563eb";
  const [baseRed, baseGreen, baseBlue] = parseHexRgb(normalized);
  let factor = 1;
  let background = normalized;
  while (contrastRatio(relativeLuminance(background), 1) < 3 && factor > 0.15) {
    factor *= 0.92;
    background = rgbToHex(
      Math.round(baseRed * factor),
      Math.round(baseGreen * factor),
      Math.round(baseBlue * factor),
    );
  }
  return background;
}

export function tagStyle(color: string): { backgroundColor: string; color: string } {
  return { backgroundColor: tagBackgroundForWhiteText(color), color: "#ffffff" };
}

const INTERNAL_RULE_HOST = "rules.subgate.invalid";

function extractPathFromRuleUrl(raw: string): { path: string; isSentinelHost: boolean; hasOrigin: boolean } {
  if (/^https?:\/\//i.test(raw)) {
    try {
      const parsed = new URL(raw);
      return {
        path: parsed.pathname,
        isSentinelHost: parsed.hostname.toLowerCase() === INTERNAL_RULE_HOST,
        hasOrigin: true,
      };
    } catch {
      return { path: raw.split(/[?#]/)[0] ?? "", isSentinelHost: false, hasOrigin: false };
    }
  }
  return { path: raw.split(/[?#]/)[0] ?? "", isSentinelHost: false, hasOrigin: false };
}

/// 从地址中提取内部规则 id（支持任意 origin 的 `/__sg/rules/<id>.ini`、哨兵域名与相对路由）。
export function internalRuleId(url: string): string | null {
  const raw = (url ?? "").trim();
  if (!raw) return null;
  const { path, isSentinelHost, hasOrigin } = extractPathFromRuleUrl(raw);
  const sgMatch = /^\/__sg\/rules\/([A-Za-z0-9._-]+)\.ini$/i.exec(path);
  if (sgMatch) return sgMatch[1]!;
  if (!hasOrigin || isSentinelHost) {
    const legacyMatch = /^\/rules\/([A-Za-z0-9._-]+)\.ini$/i.exec(path);
    if (legacyMatch) return legacyMatch[1]!;
  }
  return null;
}

/// 判断两个规则地址是否指向同一条规则（支持内部规则的不同 URL 形态比较）。
export function sameRuleConfigUrl(a: string, b: string): boolean {
  const left = (a ?? "").trim();
  const right = (b ?? "").trim();
  if (!left || !right) return left === right;
  if (left === right) return true;
  const leftId = internalRuleId(left);
  const rightId = internalRuleId(right);
  return leftId !== null && leftId === rightId;
}

/// 内部规则引用（相对路由、哨兵域名或带本站 origin 的 `/__sg/rules/`）无需按 http(s) 地址校验。
export function isInternalRuleUrl(url: string): boolean {
  return internalRuleId(url) !== null;
}

function splitUrlQueryAndHash(raw: string): { base: string; query: string; hash: string } {
  const hashIdx = raw.indexOf("#");
  const withoutHash = hashIdx >= 0 ? raw.slice(0, hashIdx) : raw;
  const hash = hashIdx >= 0 ? raw.slice(hashIdx) : "";
  const qIdx = withoutHash.indexOf("?");
  if (qIdx < 0) return { base: withoutHash, query: "", hash };
  return {
    base: withoutHash.slice(0, qIdx),
    query: withoutHash.slice(qIdx + 1),
    hash,
  };
}

/// 展示用地址：把内部规则的 config/url 参数替换成 rule:<id>，避免暴露内部路径与哨兵域名；保留二次 `?` 与 `#fragment`。
export function ruleAwareDisplayUrl(url: string): string {
  const raw = (url ?? "").trim();
  if (!raw) return raw;
  const { base, query, hash } = splitUrlQueryAndHash(raw);
  if (!query) {
    const directId = internalRuleId(raw);
    return directId ? `rule:${directId}${hash}` : raw;
  }
  const kept = query.split("&").map((pair) => {
    const index = pair.indexOf("=");
    const key = index >= 0 ? pair.slice(0, index) : pair;
    if (!/^(?:config|url)$/i.test(key)) return pair;
    let value = index >= 0 ? pair.slice(index + 1) : "";
    for (let i = 0; i < 2; i += 1) {
      try {
        const next = decodeURIComponent(value);
        if (next === value) break;
        value = next;
      } catch {
        break;
      }
    }
    const id = internalRuleId(value);
    if (id) return `${key}=rule:${id}`;
    if (/\/__sg\/f\//i.test(value)) return `${key}=internal:callback`;
    return pair;
  });
  return kept.length > 0 ? `${base}?${kept.join("&")}${hash}` : `${base}${hash}`;
}

export function copyRemoteConfigTags(tags?: RemoteConfigTag[]): RemoteConfigTag[] {
  return (tags ?? []).map((tag) => ({ text: tag.text, color: tag.color }));
}
