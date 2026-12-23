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

/** Choose a readable text color (white or dark) for a tag background. */
export function tagTextColor(color: string): string {
  const normalized = normalizeHexColor(color) ?? "#2563eb";
  const background = relativeLuminance(normalized);
  const dark = relativeLuminance("#111827");
  return contrastRatio(background, 1) >= contrastRatio(background, dark) ? "#ffffff" : "#111827";
}

export function tagStyle(color: string): { backgroundColor: string; color: string } {
  const normalized = normalizeHexColor(color) ?? "#2563eb";
  return { backgroundColor: normalized, color: tagTextColor(normalized) };
}

export function copyRemoteConfigTags(tags?: RemoteConfigTag[]): RemoteConfigTag[] {
  return (tags ?? []).map((tag) => ({ text: tag.text, color: tag.color }));
}
