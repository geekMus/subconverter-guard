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

/// 从地址中提取内部规则 id（支持哨兵域名与相对路由）。
export function internalRuleId(url: string): string | null {
  const raw = (url ?? "").trim();
  if (!raw) return null;
  const origin = `https://${INTERNAL_RULE_HOST}`;
  const withoutOrigin = raw.startsWith(origin) ? raw.slice(origin.length) : raw;
  const path = withoutOrigin.split(/[?#]/)[0] ?? "";
  const match = /^\/(?:__sg\/)?rules\/([A-Za-z0-9._-]+)\.ini$/.exec(path);
  return match ? match[1]! : null;
}

/// 内部规则引用（相对路由或哨兵域名）无需按 http(s) 地址校验。
export function isInternalRuleUrl(url: string): boolean {
  return internalRuleId(url) !== null;
}

/// 展示用地址：把内部规则的 config/url 参数替换成 rule:<id>，避免暴露哨兵域名。
export function ruleAwareDisplayUrl(url: string): string {
  const raw = (url ?? "").trim();
  if (!raw) return raw;
  const directId = internalRuleId(raw);
  if (directId && !raw.includes("?") && !raw.includes("&")) return `rule:${directId}`;
  const [base, query] = raw.split("?", 2);
  if (!query) return raw;
  const kept = query.split("&").map((pair) => {
    const index = pair.indexOf("=");
    const key = index >= 0 ? pair.slice(0, index) : pair;
    if (!/^(?:config|url)$/i.test(key)) return pair;
    let value = index >= 0 ? pair.slice(index + 1) : "";
    try {
      value = decodeURIComponent(value);
    } catch {
      // keep the raw value when it is not valid percent-encoding
    }
    const id = internalRuleId(value);
    return id ? `${key}=rule:${id}` : pair;
  });
  return kept.length > 0 ? `${base}?${kept.join("&")}` : (base ?? raw);
}

export function copyRemoteConfigTags(tags?: RemoteConfigTag[]): RemoteConfigTag[] {
  return (tags ?? []).map((tag) => ({ text: tag.text, color: tag.color }));
}
