/*!
 * subconverter-guard · Copyright (c) geekMus
 * Source: https://github.com/geekMus/subconverter-guard
 */

/** 版本号以数字开头时补 v，与侧栏胶囊显示一致。 */
export function formatVersionLabel(version: string | null | undefined): string {
  const value = (version ?? "").trim();
  if (!value) return "";
  return /^\d/.test(value) ? `v${value}` : value;
}
