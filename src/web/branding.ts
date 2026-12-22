import { reactive } from "vue";
import defaultBrandIcon from "./assets/brand-mark.svg";

export const DEFAULT_BRAND_NAME = "Subgate";
export { defaultBrandIcon };

export const branding = reactive({
  name: DEFAULT_BRAND_NAME,
  icon: "",
});

export function normalizeBrandName(value?: string | null): string {
  const trimmed = (value ?? "").trim();
  return trimmed || DEFAULT_BRAND_NAME;
}

export function applyDocumentBranding() {
  if (typeof document === "undefined") return;
  document.title = `${branding.name} · 订阅转换防护后台`;
  const href = branding.icon || defaultBrandIcon;
  let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
  if (!link) {
    link = document.createElement("link");
    link.rel = "icon";
    document.head.appendChild(link);
  }
  if (href.startsWith("data:")) {
    link.removeAttribute("type");
  } else if (/\.svg(?:[?#]|$)/i.test(href)) {
    link.type = "image/svg+xml";
  } else {
    link.type = "image/png";
  }
  link.href = href;
}

export function applyBranding(input?: { brandName?: string | null; brandIcon?: string | null } | null) {
  if (!input) return;
  branding.name = normalizeBrandName(input.brandName);
  branding.icon = (input.brandIcon ?? "").trim();
  applyDocumentBranding();
}
