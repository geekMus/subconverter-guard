/*!
 * subconverter-guard · Copyright (c) geekMus
 * Source: https://github.com/geekMus/subconverter-guard
 */

export const COPYRIGHT_YEAR = new Date().getFullYear();

export const PROJECT_LINKS = [
  { key: "repo", label: "GitHub", href: "https://github.com/geekMus/subconverter-guard" },
  { key: "docs", label: "文档", href: "https://github.com/geekMus/subconverter-guard/blob/main/docs/GUIDE.md" },
  { key: "releases", label: "更新", href: "https://github.com/geekMus/subconverter-guard/releases" },
  { key: "issues", label: "反馈", href: "https://github.com/geekMus/subconverter-guard/issues" },
] as const;

/** 版本号以数字开头时补 v，与侧栏胶囊显示一致。 */
export function formatVersionLabel(version: string | null | undefined): string {
  const value = (version ?? "").trim();
  if (!value) return "";
  return /^\d/.test(value) ? `v${value}` : value;
}
