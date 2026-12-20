import type { IpGeoInfo } from "@shared/types";
import { reactive } from "vue";
import { api } from "./api";

const cache = reactive<Record<string, IpGeoInfo | null>>({});
const inflight = new Set<string>();
let regionNames: Intl.DisplayNames | null | undefined;

function localizedCountry(code?: string, fallback?: string): string {
  if (regionNames === undefined) {
    try {
      regionNames =
        typeof Intl !== "undefined" && "DisplayNames" in Intl
          ? new Intl.DisplayNames(["zh-CN"], { type: "region" })
          : null;
    } catch {
      regionNames = null;
    }
  }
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

export function formatIpGeo(geo: IpGeoInfo | null | undefined): string {
  if (!geo) return "";
  if (geo.special) return geo.special;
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
      for (const ip of batch) cache[ip] = null;
      for (const item of result.items ?? []) {
        if (item.ip) cache[item.ip] = item;
      }
    }
  } catch {
    // Geolocation is best-effort; never block log rendering on lookup failure.
  } finally {
    for (const ip of need) inflight.delete(ip);
  }
}
