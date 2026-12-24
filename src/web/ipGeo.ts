import type { IpGeoInfo } from "@shared/types";
import { localeTag, t } from "@shared/i18n";
import { reactive } from "vue";
import { api } from "./api";

const cache = reactive<Record<string, IpGeoInfo | null>>({});
const inflight = new Set<string>();
const MAX_CACHE_ENTRIES = 1000;

function cacheIpGeo(ip: string, info: IpGeoInfo | null): void {
  if (!(ip in cache) && Object.keys(cache).length >= MAX_CACHE_ENTRIES) {
    const oldest = Object.keys(cache)[0];
    if (oldest !== undefined) delete cache[oldest];
  }
  cache[ip] = info;
}
const regionNamesByLocale = new Map<string, Intl.DisplayNames | null>();

function localizedCountry(code?: string, fallback?: string): string {
  const displayLocale = localeTag();
  if (!regionNamesByLocale.has(displayLocale)) {
    let names: Intl.DisplayNames | null = null;
    try {
      names =
        typeof Intl !== "undefined" && "DisplayNames" in Intl
          ? new Intl.DisplayNames([displayLocale], { type: "region" })
          : null;
    } catch {
      names = null;
    }
    regionNamesByLocale.set(displayLocale, names);
  }
  const regionNames = regionNamesByLocale.get(displayLocale) ?? null;
  if (code && regionNames) {
    try {
      const name = regionNames.of(code.toUpperCase());
      if (name && name.toUpperCase() !== code.toUpperCase()) return name;
    } catch {
      // fall back to provider strings
    }
  }
  return fallback ?? code ?? "";
}

// 后端特殊地址标签在缓存或旧响应中可能保留中文；用码点匹配并通过 t() 输出当前语言。
const SPECIAL_LABELS = {
  unknown: String.fromCodePoint(0x672a, 0x77e5, 0x5730, 0x5740),
  loopback: String.fromCodePoint(0x672c, 0x673a, 0x56de, 0x73af),
  lan: String.fromCodePoint(0x5c40, 0x57df, 0x7f51),
  linkLocal: String.fromCodePoint(0x94fe, 0x8def, 0x672c, 0x5730),
  multicast: String.fromCodePoint(0x7ec4, 0x64ad, 0x5730, 0x5740),
  unspecified: String.fromCodePoint(0x672a, 0x6307, 0x5b9a, 0x5730, 0x5740),
  reserved: String.fromCodePoint(0x4fdd, 0x7559, 0x5730, 0x5740),
  cgnat: String.fromCodePoint(0x8fd0, 0x8425, 0x5546, 0x5171, 0x4eab, 0x5730, 0x5740),
} as const;

function localizedSpecial(label: string): string {
  switch (label) {
    case SPECIAL_LABELS.unknown:
      return t("未知地址");
    case SPECIAL_LABELS.loopback:
      return t("本机回环");
    case SPECIAL_LABELS.lan:
      return t("局域网");
    case SPECIAL_LABELS.linkLocal:
      return t("链路本地");
    case SPECIAL_LABELS.multicast:
      return t("组播地址");
    case SPECIAL_LABELS.unspecified:
      return t("未指定地址");
    case SPECIAL_LABELS.reserved:
      return t("保留地址");
    case SPECIAL_LABELS.cgnat:
      return t("运营商共享地址");
    default:
      return label;
  }
}

export function formatIpGeo(geo: IpGeoInfo | null | undefined): string {
  if (!geo) return "";
  if (geo.special) return localizedSpecial(geo.special);
  const country = localizedCountry(geo.countryCode, geo.country);
  const parts: string[] = [];
  const pushUnique = (value: string | undefined) => {
    const trimmed = value?.trim();
    if (!trimmed) return;
    if (parts.some((p) => p.toLowerCase() === trimmed.toLowerCase())) return;
    parts.push(trimmed);
  };
  pushUnique(country);
  pushUnique(geo.region);
  pushUnique(geo.city);
  pushUnique(geo.isp || geo.organization);
  if (geo.asn) parts.push(`AS${geo.asn}`);
  return parts.join(" · ");
}

export function ipGeoText(ip: string): string {
  return formatIpGeo(cache[ip] ?? null);
}

export async function ensureIpGeo(ips: string[]): Promise<void> {
  const need = [
    ...new Set(
      ips
        .map((ip) => ip.trim())
        .filter((ip) => ip && !(ip in cache) && !inflight.has(ip)),
    ),
  ];
  if (need.length === 0) return;
  for (const ip of need) inflight.add(ip);
  try {
    for (let offset = 0; offset < need.length; offset += 100) {
      const batch = need.slice(offset, offset + 100);
      const result = await api.ipGeo(batch);
      for (const ip of batch) cacheIpGeo(ip, null);
      for (const item of result.items ?? []) {
        if (item.ip) cacheIpGeo(item.ip, item);
      }
    }
  } catch {
    // Geolocation is best-effort; never block log rendering on lookup failure.
  } finally {
    for (const ip of need) inflight.delete(ip);
  }
}
