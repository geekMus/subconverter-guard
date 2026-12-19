import type { BlacklistType, RequestAction } from "@shared/types";

export const BLACKLIST_TYPE_META: Record<BlacklistType, { label: string; placeholder: string; hint: string }> = {
  ip: {
    label: "IP",
    placeholder: "例如 1.2.3.4",
    hint: "精确匹配单个 IPv4 或 IPv6 地址",
  },
  cidr: {
    label: "CIDR 网段",
    placeholder: "例如 203.0.113.0/24",
    hint: "匹配整个 IPv4 / IPv6 子网段",
  },
  domain: {
    label: "域名",
    placeholder: "例如 bad-provider.com",
    hint: "匹配订阅源或远程配置域名及其子域名",
  },
  url: {
    label: "订阅 URL",
    placeholder: "例如 example.com/api/v1/subscribe?token=abc",
    hint: "子串匹配完整订阅地址或远程配置地址",
  },
  sub_id: {
    label: "订阅 ID",
    placeholder: "例如 abc123token",
    hint: "精确匹配提取出的订阅 ID / Token",
  },
  ua: {
    label: "User-Agent",
    placeholder: "例如 python-requests",
    hint: "不区分大小写子串匹配客户端 UA",
  },
};

export const ACTION_META: Record<RequestAction, { label: string; className: string }> = {
  allow: {
    label: "放行",
    className: "bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 border-emerald-500/25",
  },
  block: {
    label: "黑名单拦截",
    className: "bg-rose-500/12 text-rose-600 dark:text-rose-400 border-rose-500/25",
  },
  ratelimit: {
    label: "频率限制",
    className: "bg-amber-500/12 text-amber-600 dark:text-amber-400 border-amber-500/25",
  },
  error: {
    label: "上游异常",
    className: "bg-orange-500/12 text-orange-600 dark:text-orange-400 border-orange-500/25",
  },
};

export function formatTime(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatFullTime(ts: number): string {
  return new Date(ts).toLocaleString("zh-CN", { hour12: false });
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
  if (expiresAt === null) return "永久";
  const diff = expiresAt - Date.now();
  if (diff <= 0) return "已过期";
  const mins = Math.floor(diff / 60000);
  if (mins < 60) return `${mins} 分钟后`;
  const hours = Math.floor(mins / 60);
  if (hours < 48) return `${hours} 小时后`;
  const days = Math.floor(hours / 24);
  return `${days} 天后`;
}

export function formatExpireUnix(expireSec?: number): string {
  if (!expireSec || expireSec <= 0) return "未知";
  return new Date(expireSec * 1000).toLocaleDateString("zh-CN");
}
