import { localeTag, t } from "@shared/i18n";
import { internalRuleId, isInternalRuleUrl } from "@shared/remoteConfig";
import type { BlacklistType, RequestAction, RequestLogRecord } from "@shared/types";

export const BLACKLIST_TYPE_META: Record<BlacklistType, { label: string; placeholder: string; hint: string }> = {
  ip: {
    label: "IP",
    get placeholder() {
      return t("例如 1.2.3.4");
    },
    get hint() {
      return t("只拦截这一个 IP 地址（支持 IPv4 / IPv6）");
    },
  },
  cidr: {
    get label() {
      return t("IP 网段");
    },
    get placeholder() {
      return t("例如 203.0.113.0/24");
    },
    get hint() {
      return t("匹配整个网段内的所有 IP，例如 203.0.113.0/24");
    },
  },
  domain: {
    get label() {
      return t("域名");
    },
    get placeholder() {
      return t("例如 bad-provider.com");
    },
    get hint() {
      return t("匹配订阅链接或规则地址的域名，以及它的子域名");
    },
  },
  url: {
    get label() {
      return t("订阅链接");
    },
    get placeholder() {
      return t("例如 example.com/api/v1/subscribe?token=abc");
    },
    get hint() {
      return t("订阅链接或规则地址中包含这段内容时就会拦截");
    },
  },
  sub_id: {
    get label() {
      return t("订阅 ID");
    },
    get placeholder() {
      return t("例如 abc123token");
    },
    get hint() {
      return t("只拦截识别出的这个订阅 ID");
    },
  },
  ua: {
    get label() {
      return t("客户端标识（UA）");
    },
    get placeholder() {
      return t("例如 python-requests");
    },
    get hint() {
      return t("匹配请求里的客户端标识（不区分大小写）");
    },
  },
};

export const ACTION_META: Record<RequestAction, { label: string; className: string }> = {
  allow: {
    get label() {
      return t("放行");
    },
    className: "st-pill--ok",
  },
  block: {
    get label() {
      return t("黑名单拦截");
    },
    className: "st-pill--danger",
  },
  ratelimit: {
    get label() {
      return t("限流");
    },
    className: "st-pill--warn",
  },
  error: {
    get label() {
      return t("后端异常");
    },
    className: "st-pill--error",
  },
};

function decodeTwice(raw: string): string {
  let current = raw;
  for (let i = 0; i < 2; i++) {
    try {
      const next = decodeURIComponent(current);
      if (next === current) break;
      current = next;
    } catch {
      break;
    }
  }
  return current;
}

export function sanitizeConfigUrl(url: string): string {
  const trimmed = (url ?? "").trim();
  if (!trimmed) return "";
  if (isInternalRuleUrl(trimmed)) return "";
  const lower = decodeTwice(trimmed).toLowerCase();
  if (
    lower.includes("/__sg/") ||
    lower.includes("rules.subgate.invalid") ||
    lower.includes("hidden.invalid")
  ) {
    return "";
  }
  return trimmed;
}

export function sanitizeLogUrl(url: string): string {
  const raw = url ?? "";
  if (!raw) return raw;
  const hashIdx = raw.indexOf("#");
  const withoutHash = hashIdx >= 0 ? raw.slice(0, hashIdx) : raw;
  const hash = hashIdx >= 0 ? raw.slice(hashIdx) : "";
  const qIdx = withoutHash.indexOf("?");
  if (qIdx < 0) {
    return sanitizeConfigUrl(withoutHash) ? raw : "";
  }
  const base = withoutHash.slice(0, qIdx);
  const query = withoutHash.slice(qIdx + 1);
  const kept = query.split("&").filter((pair) => {
    const index = pair.indexOf("=");
    const key = index >= 0 ? pair.slice(0, index) : pair;
    if (!/^(?:config|url)$/i.test(key)) return true;
    const rawValue = index >= 0 ? pair.slice(index + 1) : "";
    const decoded = decodeTwice(rawValue);
    const lower = decoded.toLowerCase();
    if (/^config$/i.test(key)) {
      return !(
        internalRuleId(decoded) !== null ||
        lower.includes("/__sg/") ||
        lower.includes("rules.subgate.invalid") ||
        lower.includes("hidden.invalid")
      );
    }
    return !(lower.includes("/__sg/f/") || lower.includes("node-mask.invalid"));
  });
  return kept.length > 0 ? `${base}?${kept.join("&")}${hash}` : `${base}${hash}`;
}

export function requestUrlOf(
  log: Pick<RequestLogRecord, "requestUrl" | "path" | "queryRaw">,
): string {
  const stored = (log.requestUrl || "").trim();
  if (stored) return sanitizeLogUrl(stored);
  const path = log.path || "";
  const query = log.queryRaw || "";
  return sanitizeLogUrl(query ? `${path}?${query}` : path);
}

export function formatTime(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatShortTime(ts: number): string {
  return formatTime(ts).slice(0, 11);
}

export function formatClock(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatFullTime(ts: number): string {
  return new Date(ts).toLocaleString(localeTag(), { hour12: false });
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatExpiry(expiresAt: number | null): string {
  if (expiresAt === null) return t("永久");
  const diff = expiresAt - Date.now();
  if (diff <= 0) return t("已过期");
  const mins = Math.floor(diff / 60000);
  if (mins < 1) return t("不足 1 分钟");
  if (mins < 60) return t("{count} 分钟后", { count: mins });
  const hours = Math.floor(mins / 60);
  if (hours < 48) return t("{count} 小时后", { count: hours });
  const days = Math.floor(hours / 24);
  return t("{count} 天后", { count: days });
}

export function formatInterval(sec: number): string {
  if (sec >= 3600 && sec % 3600 === 0) return t("{count} 小时", { count: sec / 3600 });
  if (sec >= 60 && sec % 60 === 0) return t("{count} 分钟", { count: sec / 60 });
  if (sec >= 60) {
    return t("{minutes} 分 {seconds} 秒", {
      minutes: Math.floor(sec / 60),
      seconds: sec % 60,
    });
  }
  return t("{count} 秒", { count: sec });
}

export function formatLatencyMs(value: number | null | undefined): string {
  if (value == null) return "—";
  return value === 0 ? "<1 ms" : `${value} ms`;
}

export function formatExpireUnix(expireSec?: number): string {
  if (!expireSec || expireSec <= 0) return t("未知");
  return new Date(expireSec * 1000).toLocaleDateString(localeTag());
}

export function routingStrategyLabel(strategy: string | null | undefined): string {
  const labels: Record<string, string> = {
    weighted_rr: t("按权重轮询"),
    least_latency: t("优先最快后端"),
    sticky: t("固定后端"),
  };
  return labels[strategy ?? "weighted_rr"] ?? t("按权重轮询");
}

export function formatTimeWindow(hours: number): string {
  if (hours === 24) return t("近 24 小时");
  if (hours === 168) return t("近 7 天");
  if (hours === 720) return t("近 30 天");
  if (hours > 0 && hours % 24 === 0) return t("近 {count} 天", { count: hours / 24 });
  return t("近 {count} 小时", { count: hours });
}
