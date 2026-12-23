<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type {
  BlacklistType,
  RequestLogRecord,
  SnapshotNodeChange,
  SubscriptionInsight,
  SubscriptionNode,
  SubscriptionSnapshotDetail,
  SubscriptionSnapshotDiff,
  SubscriptionSnapshotSummary,
} from "@shared/types";
import { Check, ChevronRight, Copy, Download, Eye, Gauge, RefreshCw, Search, ShieldBan, Trash2 } from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { ACTION_META, formatBytes, formatClock, formatFullTime, formatTime, formatTimeWindow } from "../format";
import { ensureIpGeo } from "../ipGeo";
import RequestLogDetail from "./RequestLogDetail.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import { useTablePageSize } from "../tablePageSize";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

function subIdCopyKey(id: string): string {
  return `sub-id:${id}`;
}

function subUrlCopyKey(id: string, url: string): string {
  return `sub-url:${id}:${url}`;
}

const items = ref<SubscriptionInsight[]>([]);
const urlDialogItem = ref<SubscriptionInsight | null>(null);
const urlDialogOpen = ref(false);
const detailItem = ref<SubscriptionInsight | null>(null);
const detailOpen = ref(false);
const detailLog = ref<RequestLogRecord | null>(null);
const detailLogs = ref<RequestLogRecord[]>([]);
const detailActiveId = ref<number | null>(null);
const detailLoading = ref(false);
const detailError = ref("");
const detailLogsLoading = ref(false);
const detailLogsError = ref("");
const snapshots = ref<SubscriptionSnapshotSummary[]>([]);
const snapshotsLoading = ref(false);
const snapshotsError = ref("");
const activeSnapshotId = ref<number | null>(null);
const snapshotDetail = ref<SubscriptionSnapshotDetail | null>(null);
const snapshotDetailLoading = ref(false);
const snapshotDetailError = ref("");
const snapshotDiff = ref<SubscriptionSnapshotDiff | null>(null);
const snapshotDiffLoading = ref(false);
const snapshotDiffError = ref("");
const diffBaselineId = ref<"auto" | number>("auto");
const pendingDeleteSnapshot = ref<SubscriptionSnapshotSummary | null>(null);
const deletingSnapshot = ref(false);
const deleteSnapshotMessage = computed(() => {
  const snapshot = pendingDeleteSnapshot.value;
  if (!snapshot) return "";
  return t(
    "确认删除该订阅快照（{time} · {target} · {nodes} 个节点）吗？删除后不可恢复，已记录的请求日志与订阅统计不受影响。",
    {
      time: formatFullTime(snapshot.createdAt),
      target: snapshot.target || t("未知格式"),
      nodes: snapshot.nodeCount,
    },
  );
});
const expandedNodeIndex = ref<number | null>(null);
function formatShortTime(ts: number): string {
  return formatTime(ts).slice(0, 11);
}

const subscriptionColumns = computed<DataTableColumn<SubscriptionInsight>[]>(() => [
  {
    key: "sub",
    label: t("订阅 ID / 域名"),
    tdClass: "min-w-0 align-middle",
    minWidth: 184,
    mobileMinWidth: 144,
    tabletMinWidth: 168,
  },
  {
    key: "url",
    label: t("订阅地址"),
    minWidth: 210,
    thClass: "hidden lg:table-cell",
    tdClass: "hidden align-middle lg:table-cell",
  },
  {
    key: "requests",
    label: t("请求"),
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-ink md:table-cell",
    width: 58,
    tabletWidth: 54,
  },
  {
    key: "nodes",
    label: t("节点"),
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-ink md:table-cell",
    width: 58,
    tabletWidth: 54,
  },
  {
    key: "traffic",
    label: t("流量使用"),
    tdClass: "st-sub-traffic min-w-[90px] sm:min-w-[130px]",
    width: 136,
    mobileWidth: 94,
    tabletWidth: 132,
  },
  { key: "expire", label: t("到期时间"), tdClass: "whitespace-nowrap", width: 108, mobileWidth: 104, tabletWidth: 100 },
  {
    key: "lastSeen",
    label: t("最近出现"),
    thClass: "hidden xl:table-cell",
    tdClass: "mono hidden whitespace-nowrap text-[11.5px] text-ink-3 xl:table-cell",
    width: 120,
  },
  {
    key: "actions",
    label: t("操作"),
    align: "right",
    fixed: "right",
    thClass: "hidden sm:table-cell",
    tdClass: "hidden whitespace-nowrap sm:table-cell",
    width: 92,
    tabletWidth: 88,
  },
]);

let detailSeq = 0;
let snapshotSeq = 0;
let snapshotDiffSeq = 0;
const loading = ref(true);
const ready = ref(false);
const query = ref("");
const statusFilter = ref("all");
const sortBy = ref("recent");
const STATUS_OPTIONS = computed(() => [
  { value: "all", label: t("全部状态") },
  { value: "expiring", label: t("7 天内到期") },
  { value: "expired", label: t("已过期") },
  { value: "lowTraffic", label: t("流量紧张") },
]);
const SORT_OPTIONS = computed(() => [
  { value: "recent", label: t("最近出现") },
  { value: "expire", label: t("到期由近到远") },
  { value: "traffic", label: t("流量使用最高") },
  { value: "requests", label: t("请求次数最多") },
]);
const SUBSCRIPTION_LIMIT = 500;
const DAY_MS = 86_400_000;
const hours = ref(24 * 30);
const HOURS_OPTIONS = computed(() => [
  { value: "24", label: t("近 24 小时") },
  { value: "168", label: t("近 7 天") },
  { value: "720", label: t("近 30 天") },
]);
const hoursValue = computed({
  get: () => String(hours.value),
  set: (value: string) => {
    hours.value = Number(value);
  },
});

const hoursLabel = computed(() => formatTimeWindow(hours.value));

function trafficRatio(item: SubscriptionInsight): number {
  if (item.total == null || item.total <= 0) return -1;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return used / item.total;
}

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  const now = Date.now();
  const result = items.value.filter((item) => {
    if (
      q &&
      !item.subId.toLowerCase().includes(q) &&
      !item.domains.some((d) => d.toLowerCase().includes(q)) &&
      !item.subUrls.some((u) => u.toLowerCase().includes(q))
    ) {
      return false;
    }
    if (statusFilter.value === "expiring") {
      if (item.expire == null || item.expire <= 0) return false;
      const left = item.expire * 1000 - now;
      return left > 0 && left <= 7 * DAY_MS;
    }
    if (statusFilter.value === "expired") {
      return item.expire != null && item.expire > 0 && item.expire * 1000 <= now;
    }
    if (statusFilter.value === "lowTraffic") {
      return trafficRatio(item) >= 0.8;
    }
    return true;
  });
  const sorted = [...result];
  if (sortBy.value === "expire") {
    const expireKey = (item: SubscriptionInsight) =>
      item.expire != null && item.expire > 0 ? item.expire : Number.MAX_SAFE_INTEGER;
    sorted.sort((a, b) => expireKey(a) - expireKey(b) || b.lastSeen - a.lastSeen);
  } else if (sortBy.value === "traffic") {
    sorted.sort((a, b) => {
      const ar = trafficRatio(a);
      const br = trafficRatio(b);
      if (ar < 0 && br < 0) return b.requests - a.requests || b.lastSeen - a.lastSeen;
      if (ar < 0) return 1;
      if (br < 0) return -1;
      return br - ar || b.requests - a.requests;
    });
  } else if (sortBy.value === "requests") {
    sorted.sort((a, b) => b.requests - a.requests || b.lastSeen - a.lastSeen);
  } else {
    sorted.sort((a, b) => b.lastSeen - a.lastSeen);
  }
  return sorted;
});

const page = ref(1);
const pageSize = useTablePageSize();
const pageCount = computed(() => Math.max(1, Math.ceil(filtered.value.length / Math.max(1, pageSize.value))));
const paged = computed(() => {
  const current = Math.min(Math.max(1, page.value), pageCount.value);
  const start = (current - 1) * pageSize.value;
  return filtered.value.slice(start, start + pageSize.value);
});

watch([query, statusFilter, sortBy, hoursValue], () => {
  page.value = 1;
});
watch(pageCount, (count) => {
  if (page.value > count) page.value = count;
});
function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
}

const summary = computed(() => {
  const now = Date.now();
  let expiringSoon = 0;
  let expired = 0;
  let requests = 0;
  let withTraffic = 0;
  for (const item of items.value) {
    requests += item.requests;
    if (item.total != null && item.total > 0) withTraffic += 1;
    if (item.expire != null && item.expire > 0) {
      const ms = item.expire * 1000 - now;
      if (ms <= 0) expired += 1;
      else if (ms <= 7 * 86_400_000) expiringSoon += 1;
    }
  }
  return {
    total: items.value.length,
    expiringSoon,
    expired,
    requests,
    withTraffic,
    limited: items.value.length >= SUBSCRIPTION_LIMIT,
  };
});

function expiryMeta(expire: number | null): { label: string; className: string } {
  if (!expire || expire <= 0) return { label: t("未知"), className: "" };
  const diff = expire * 1000 - Date.now();
  if (diff <= 0) return { label: t("已过期"), className: "st-pill--danger" };
  if (diff < DAY_MS) return { label: t("不足 1 天"), className: "st-pill--warn" };
  if (diff <= 7 * DAY_MS) {
    return {
      label: t("{count} 天后到期", { count: Math.ceil(diff / DAY_MS) }),
      className: "st-pill--warn",
    };
  }
  return {
    label: new Date(expire * 1000).toLocaleDateString(localeTag()),
    className: "st-pill--ok",
  };
}

const hasActiveFilter = computed(() => Boolean(query.value.trim()) || statusFilter.value !== "all");
const emptyTitle = computed(() => (hasActiveFilter.value ? t("没有匹配的订阅") : t("暂无订阅数据")));
const emptyDesc = computed(() => {
  if (query.value.trim()) return t("换个订阅 ID、订阅地址或域名关键词试试");
  if (statusFilter.value !== "all") return t("当前筛选没有结果，换个状态或调整时间范围试试");
  return t("只有后端确认是订阅配置的请求才会出现在这里");
});

function trafficInfo(item: SubscriptionInsight) {
  const has = item.total != null && item.total > 0;
  if (!has) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  const percent = Math.max(0, Math.min(100, Math.round((used / (item.total ?? 1)) * 100)));
  return { used, total: item.total ?? 0, percent };
}

function trafficTone(item: SubscriptionInsight): string {
  const percent = trafficInfo(item)?.percent ?? 0;
  return percent >= 90 ? "bg-danger" : percent >= 70 ? "bg-warn" : "bg-brand-text";
}

function firstUrl(item: SubscriptionInsight): string {
  return item.subUrls[0] ?? "";
}

function openUrlDialog(item: SubscriptionInsight) {
  urlDialogItem.value = item;
  urlDialogOpen.value = true;
}

function closeUrlDialog() {
  urlDialogOpen.value = false;
}

function onUrlDialogClosed() {
  if (!urlDialogOpen.value) urlDialogItem.value = null;
}

function selectDetailLog(log: RequestLogRecord) {
  detailLog.value = log;
  detailActiveId.value = log.id;
  void ensureIpGeo([log.clientIp]);
}

function snapshotParseMeta(status: string): { label: string; className: string } {
  switch (status) {
    case "ok":
      return { label: t("解析完成"), className: "st-pill--ok" };
    case "partial":
      return { label: t("部分解析"), className: "st-pill--warn" };
    case "error":
      return { label: t("解析失败"), className: "st-pill--danger" };
    case "unsupported":
      return { label: t("未识别格式"), className: "" };
    default:
      return { label: status || t("未知状态"), className: "" };
  }
}

function snapshotStorageLabel(snapshot: SubscriptionSnapshotSummary): string {
  const encrypted = snapshot.encoding.includes("aesgcm");
  const compressed = snapshot.encoding.startsWith("gzip");
  if (encrypted && compressed) return t("gzip 压缩 + 加密");
  if (encrypted) return t("加密存储");
  if (compressed) return t("gzip 压缩");
  return t("原始存储");
}

function snapshotLabel(snapshot: SubscriptionSnapshotSummary): string {
  const seen =
    snapshot.seenCount > 1 ? t(" · 出现 {count} 次", { count: snapshot.seenCount }) : "";
  return t("{time} · {target} · {nodes} 个节点{seen}", {
    time: formatFullTime(snapshot.createdAt),
    target: snapshot.target || t("未知格式"),
    nodes: snapshot.nodeCount,
    seen,
  });
}

const snapshotNodeColumns = computed<DataTableColumn<SubscriptionNode>[]>(() => [
  {
    key: "index",
    label: "#",
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden text-[11px] text-ink-3 md:table-cell",
  },
  { key: "name", label: t("节点名称"), tdClass: "max-w-[220px] break-words" },
  {
    key: "protocol",
    label: t("协议"),
    thClass: "hidden sm:table-cell",
    tdClass: "hidden sm:table-cell",
  },
  {
    key: "server",
    label: t("服务器"),
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden max-w-[220px] break-all text-[11px] text-ink-2 md:table-cell",
  },
  {
    key: "port",
    label: t("端口"),
    align: "right",
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden text-[11px] md:table-cell",
  },
  { key: "actions", label: t("详情"), align: "right", width: 80, mobileWidth: 80 },
]);

const recentLogColumns = computed<DataTableColumn<RequestLogRecord>[]>(() => [
  {
    key: "time",
    label: t("时间"),
    tdClass: "mono text-[11px] whitespace-nowrap text-ink-2",
    mobileMinWidth: 84,
  },
  { key: "result", label: t("结果"), tdClass: "whitespace-nowrap", mobileWidth: 108 },
  {
    key: "nodes",
    label: t("节点"),
    align: "right",
    thClass: "hidden sm:table-cell",
    tdClass: "mono hidden sm:table-cell",
  },
  { key: "traffic", label: t("流量"), align: "right", tdClass: "mono text-[11px] text-ink-2", mobileMinWidth: 112 },
  {
    key: "latency",
    label: t("耗时"),
    align: "right",
    thClass: "hidden md:table-cell",
    tdClass: "mono hidden md:table-cell",
  },
]);

const snapshotOptions = computed(() =>
  snapshots.value.map((snapshot) => ({ value: String(snapshot.id), label: snapshotLabel(snapshot) })),
);

const baselineOptions = computed(() => [
  { value: "auto", label: t("自动（上一版本）") },
  ...snapshots.value
    .filter((snapshot) => snapshot.id !== activeSnapshotId.value)
    .map((snapshot) => ({ value: String(snapshot.id), label: snapshotLabel(snapshot) })),
]);

const baselineValue = computed({
  get: () => (diffBaselineId.value === "auto" ? "auto" : String(diffBaselineId.value)),
  set: (value: string) => {
    diffBaselineId.value = value === "auto" ? "auto" : Number(value);
    loadSnapshotDiff();
  },
});

const activeSnapshotSummary = computed<SubscriptionSnapshotSummary | null>(() => {
  if (!activeSnapshotId.value) return null;
  return snapshots.value.find((snapshot) => snapshot.id === activeSnapshotId.value) ?? snapshotDetail.value?.snapshot ?? null;
});

const activeSnapshotValue = computed({
  get: () => (activeSnapshotId.value != null ? String(activeSnapshotId.value) : ""),
  set: (value: string) => {
    const snapshot = snapshots.value.find((item) => String(item.id) === value);
    if (snapshot) selectSnapshot(snapshot);
  },
});

function loadSnapshotDiff() {
  const snapshotId = activeSnapshotId.value;
  if (!snapshotId) {
    snapshotDiff.value = null;
    snapshotDiffLoading.value = false;
    return;
  }
  snapshotDiff.value = null;
  snapshotDiffError.value = "";
  snapshotDiffLoading.value = true;
  const seq = ++snapshotDiffSeq;
  const against = diffBaselineId.value === "auto" ? undefined : diffBaselineId.value;
  api
    .snapshotDiff(snapshotId, against)
    .then((diff) => {
      if (seq !== snapshotDiffSeq) return;
      snapshotDiff.value = diff;
    })
    .catch((err) => {
      if (seq !== snapshotDiffSeq) return;
      snapshotDiffError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (seq === snapshotDiffSeq) snapshotDiffLoading.value = false;
    });
}

function selectSnapshot(snapshot: SubscriptionSnapshotSummary) {
  activeSnapshotId.value = snapshot.id;
  diffBaselineId.value = "auto";
  expandedNodeIndex.value = null;
  snapshotDetail.value = null;
  snapshotDetailError.value = "";
  snapshotDetailLoading.value = true;
  const seq = ++snapshotSeq;
  api
    .snapshotDetail(snapshot.id)
    .then((detail) => {
      if (seq !== snapshotSeq) return;
      snapshotDetail.value = detail;
    })
    .catch((err) => {
      if (seq !== snapshotSeq) return;
      snapshotDetailError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (seq === snapshotSeq) snapshotDetailLoading.value = false;
    });
  loadSnapshotDiff();
}

function nodeEndpoint(node: SubscriptionNode): string {
  const server = node.server || "—";
  return node.port != null ? `${server}:${node.port}` : server;
}

function nodeChipTitle(node: SubscriptionNode): string {
  return `${node.name} · ${node.protocol || "unknown"} · ${nodeEndpoint(node)}`;
}

function changeFieldLabel(field: string): string {
  switch (field) {
    case "name":
      return t("名称");
    case "protocol":
      return t("协议");
    case "server":
      return t("服务器");
    case "port":
      return t("端口");
    case "config":
      return t("配置");
    default:
      return field;
  }
}

function changeFieldsLabel(fields: string[]): string {
  return fields.map(changeFieldLabel).join(" / ");
}

function changeDetailText(change: SnapshotNodeChange): string {
  const parts: string[] = [];
  if (change.fields.includes("name")) {
    parts.push(t("名称 {before} → {after}", { before: change.before.name, after: change.after.name }));
  }
  if (change.fields.includes("protocol")) {
    parts.push(
      t("协议 {before} → {after}", {
        before: change.before.protocol || "—",
        after: change.after.protocol || "—",
      }),
    );
  }
  if (change.fields.includes("server") || change.fields.includes("port")) {
    parts.push(`${nodeEndpoint(change.before)} → ${nodeEndpoint(change.after)}`);
  }
  if (change.fields.includes("config")) {
    parts.push(t("配置参数变更"));
  }
  return parts.join(t("；"));
}

function toggleNodeDetail(index: number) {
  expandedNodeIndex.value = expandedNodeIndex.value === index ? null : index;
}

function formatNodeDetail(node: SubscriptionNode): string {
  try {
    return JSON.stringify(node.detail, null, 2);
  } catch {
    return String(node.detail);
  }
}

function exportSubscriptions(format: "csv" | "json") {
  window.location.assign(
    api.subscriptionsExportUrl({ hours: hours.value, limit: SUBSCRIPTION_LIMIT, format }),
  );
}

function downloadSnapshot(snapshot: SubscriptionSnapshotSummary) {
  window.location.assign(api.snapshotDownloadUrl(snapshot.id));
}

async function confirmDeleteSnapshot() {
  const target = pendingDeleteSnapshot.value;
  if (!target || deletingSnapshot.value) return;
  deletingSnapshot.value = true;
  try {
    await api.deleteSnapshot(target.id);
    emit("notify", t("已删除订阅快照"), "ok");
    const index = snapshots.value.findIndex((item) => item.id === target.id);
    snapshots.value = snapshots.value.filter((item) => item.id !== target.id);
    pendingDeleteSnapshot.value = null;
    if (activeSnapshotId.value === target.id) {
      const next = snapshots.value[Math.min(Math.max(index, 0), snapshots.value.length - 1)];
      if (next) selectSnapshot(next);
      else resetSnapshotState();
    }
  } catch (err) {
    emit(
      "notify",
      t("删除订阅快照失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    deletingSnapshot.value = false;
  }
}

function resetSnapshotState() {
  snapshotSeq += 1;
  snapshotDiffSeq += 1;
  snapshots.value = [];
  snapshotsLoading.value = false;
  snapshotsError.value = "";
  activeSnapshotId.value = null;
  snapshotDetail.value = null;
  snapshotDetailLoading.value = false;
  snapshotDetailError.value = "";
  snapshotDiff.value = null;
  snapshotDiffLoading.value = false;
  snapshotDiffError.value = "";
  diffBaselineId.value = "auto";
  pendingDeleteSnapshot.value = null;
  deletingSnapshot.value = false;
  expandedNodeIndex.value = null;
}

function openDetail(item: SubscriptionInsight) {
  const seq = ++detailSeq;
  detailOpen.value = true;
  detailItem.value = item;
  detailLog.value = null;
  detailLogs.value = [];
  detailLogsError.value = "";
  detailError.value = "";
  detailActiveId.value = item.latestLogId || null;
  resetSnapshotState();
  detailLoading.value = true;
  detailLogsLoading.value = true;
  snapshotsLoading.value = true;
  const snapSeq = detailSeq;
  api
    .subscriptionSnapshots(item.subId, 30)
    .then((result) => {
      if (snapSeq !== detailSeq) return;
      snapshots.value = result;
      const first = result[0];
      if (first) selectSnapshot(first);
    })
    .catch((err) => {
      if (snapSeq !== detailSeq) return;
      snapshotsError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (snapSeq === detailSeq) snapshotsLoading.value = false;
    });
  if (!item.latestLogId) {
    detailLoading.value = false;
    detailLogsLoading.value = false;
    detailError.value = t("没有可用的请求日志");
    return;
  }
  api
    .logDetail(item.latestLogId)
    .then((log) => {
      if (seq !== detailSeq) return;
      selectDetailLog(log);
    })
    .catch((err) => {
      if (seq !== detailSeq) return;
      detailError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (seq === detailSeq) detailLoading.value = false;
    });
  api
    .logs({ subId: item.subId, pageSize: 50 })
    .then((res) => {
      if (seq !== detailSeq) return;
      detailLogs.value = res.items.filter((log) => log.responseKind === "subscription");
      void ensureIpGeo(detailLogs.value.slice(0, 20).map((log) => log.clientIp));
    })
    .catch((err) => {
      if (seq !== detailSeq) return;
      detailLogsError.value = err instanceof Error ? err.message : t("未知错误");
    })
    .finally(() => {
      if (seq === detailSeq) detailLogsLoading.value = false;
    });
}

function closeDetail() {
  detailOpen.value = false;
  detailSeq += 1;
}

function clearDetailData() {
  detailItem.value = null;
  detailLog.value = null;
  detailLogs.value = [];
  detailActiveId.value = null;
  detailError.value = "";
  detailLogsError.value = "";
  detailLoading.value = false;
  detailLogsLoading.value = false;
  resetSnapshotState();
}

// 等待关闭过渡结束再清空详情数据，避免关闭动画中内容提前消失
function onDetailClosed() {
  if (!detailOpen.value) clearDetailData();
}

function onDetailOpenChange(open: boolean) {
  if (open) {
    detailOpen.value = true;
  } else {
    closeDetail();
  }
}

function banFromDetail(payload: { type: BlacklistType; pattern: string; reason: string }) {
  emit("quickBan", payload);
}

function forwardNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
}

function logTrafficSummary(log: RequestLogRecord, compact = false): string {
  const info = log.userinfo;
  if (!info || !info.total || info.total <= 0) return "—";
  const used = (info.upload ?? 0) + (info.download ?? 0);
  const usedText = formatBytes(used);
  const totalText = formatBytes(info.total);
  if (!compact) return usedText + " / " + totalText;
  const [usedValue, usedUnit] = usedText.split(" ");
  const [totalValue, totalUnit] = totalText.split(" ");
  return usedUnit === totalUnit ? `${usedValue}/${totalValue} ${totalUnit}` : `${usedText}/${totalText}`;
}

interface TrendChart {
  points: Array<{ ts: number; value: number; x: number; y: number }>;
  min: number;
  max: number;
  latest: number;
  polyline: string;
}

function buildTrend(points: Array<{ ts: number; value: number }>): TrendChart {
  if (points.length === 0) {
    return { points: [], min: 0, max: 0, latest: 0, polyline: "" };
  }
  const width = 320;
  const height = 56;
  const pad = 4;
  const min = Math.min(...points.map((point) => point.value));
  const max = Math.max(...points.map((point) => point.value));
  const span = max - min || 1;
  const coords = points.map((point, index) => {
    const x =
      points.length === 1 ? width / 2 : pad + (index / (points.length - 1)) * (width - pad * 2);
    const y = height - pad - ((point.value - min) / span) * (height - pad * 2);
    return {
      ...point,
      x: Math.round(x * 10) / 10,
      y: Math.round(y * 10) / 10,
    };
  });
  return {
    points: coords,
    min,
    max,
    latest: points[points.length - 1]!.value,
    polyline: coords.map((point) => point.x + "," + point.y).join(" "),
  };
}

const nodeTrend = computed(() => {
  const points = [...detailLogs.value]
    .reverse()
    .filter((log) => log.nodeCount != null)
    .map((log) => ({ ts: log.ts, value: log.nodeCount as number }));
  return buildTrend(points);
});

const trafficTrend = computed(() => {
  const points: Array<{ ts: number; value: number }> = [];
  for (const log of [...detailLogs.value].reverse()) {
    const info = log.userinfo;
    if (!info?.total || info.total <= 0) continue;
    const used = (info.upload ?? 0) + (info.download ?? 0);
    const percent = Math.max(0, Math.min(100, Math.round((used / info.total) * 100)));
    points.push({ ts: log.ts, value: percent });
  }
  return buildTrend(points);
});

function banUrlFromDialog(url: string) {
  if (!urlDialogItem.value) return;
  const subId = urlDialogItem.value.subId;
  emit("quickBan", { type: "url", pattern: url, reason: t("来自订阅统计 {id}", { id: subId }) });
}

async function copyText(text: string, key = "") {
  try {
    await copyToClipboard(text);
    if (key) markCopied(key);
    emit("notify", t("已复制到剪贴板"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const result = await api.subscriptions(hours.value, SUBSCRIPTION_LIMIT);
    if (seq === loadSeq) items.value = result;
  } catch (err) {
    if (seq === loadSeq) {
      emit(
        "notify",
        t("加载订阅统计失败：{reason}", {
          reason: err instanceof Error ? err.message : t("未知错误"),
        }),
        "err",
      );
    }
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
      ready.value = true;
    }
  }
}

watch(hours, () => {
  void load();
});

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('正在加载订阅统计...')" />
    <template v-else>
    <section class="st-card st-stats-card" :aria-label="t('订阅概览指标')">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("订阅总数") }}</p>
          <p class="st-stat-value">{{ summary.total }}</p>
          <p class="st-stat-meta">
            {{
              summary.limited
                ? t("{range}内最近 {count} 个已确认订阅", {
                    range: hoursLabel,
                    count: SUBSCRIPTION_LIMIT,
                  })
                : t("{range}内已确认的订阅 ID", { range: hoursLabel })
            }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("到期提醒") }}</p>
          <p class="st-stat-value">
            {{ summary.expiringSoon }}
            <span class="st-stat-value__unit">/ {{ summary.expired }}</span>
          </p>
          <p class="st-stat-meta">{{ t("7 天内到期 / 已过期") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("累计请求") }}</p>
          <p class="st-stat-value">{{ summary.requests.toLocaleString() }}</p>
          <p class="st-stat-meta">{{ t("已确认的订阅请求次数") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">
            <span class="sm:hidden">{{ t("有流量") }}</span>
            <span class="hidden sm:inline">{{ t("有流量数据") }}</span>
          </p>
          <p class="st-stat-value">{{ summary.withTraffic }}</p>
          <p class="st-stat-meta">{{ t("能读取到流量用量的订阅") }}</p>
        </div>
      </div>
    </section>

    <div class="st-card st-toolbar-card">
      <div class="st-subs-filters flex flex-wrap items-end gap-2">
        <label class="st-filter-field min-w-0 flex-1 sm:min-w-[200px]">
          <span class="st-filter-label">{{ t("搜索订阅") }}</span>
          <el-input v-model="query" :placeholder="t('订阅 ID / 域名')" clearable>
            <template #prefix>
              <Search class="h-3.5 w-3.5" />
            </template>
          </el-input>
        </label>
        <div class="st-filter-field w-full sm:w-[136px] sm:shrink-0">
          <span class="st-filter-label">{{ t("状态") }}</span>
          <UiSelect v-model="statusFilter" :options="STATUS_OPTIONS" :aria-label="t('订阅状态筛选')" />
        </div>
        <div class="st-filter-field w-full sm:w-[164px] sm:shrink-0">
          <span class="st-filter-label">{{ t("排序") }}</span>
          <UiSelect v-model="sortBy" :options="SORT_OPTIONS" :aria-label="t('订阅排序')" />
        </div>
        <div class="st-filter-field w-full sm:w-[142px] sm:shrink-0">
          <span class="st-filter-label">{{ t("时间范围") }}</span>
          <UiSelect v-model="hoursValue" :options="HOURS_OPTIONS" :aria-label="t('时间范围')" />
        </div>
        <div class="st-subs-actions flex w-full items-center gap-2 sm:contents">
          <UiButton
            @click="exportSubscriptions('csv')"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 px-2.5 sm:flex-none sm:shrink-0"
            :title="t('导出当前时间范围内的订阅汇总 CSV')"
          >
            <Download class="h-3.5 w-3.5" />
            CSV
          </UiButton>
          <UiButton
            @click="exportSubscriptions('json')"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 px-2.5 sm:flex-none sm:shrink-0"
            :title="t('导出当前时间范围内的订阅汇总 JSON')"
          >
            <Download class="h-3.5 w-3.5" />
            JSON
          </UiButton>
          <UiButton
            :disabled="loading"
            @click="load"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 sm:flex-none sm:shrink-0"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("刷新") }}
          </UiButton>
        </div>
      </div>
    </div>

    <div class="st-card st-table-card overflow-hidden">
      <DataTable
        :columns="subscriptionColumns"
        :rows="paged"
        :row-key="(row) => row.subId"
        :label="t('订阅统计')"
        :loading="loading && items.length === 0"
        :skeleton-rows="5"
        :empty="!loading && filtered.length === 0"
        fill
        clickable-rows
        @row-click="openDetail"
      >
        <template #head-nodes>
          <span :title="t('只统计能识别的订阅格式；旧日志或未知格式会显示 —')">{{ t("节点") }}</span>
        </template>
        <template #cell-sub="{ row: item }">
          <div class="flex min-w-0 items-center gap-1">
            <span class="st-table-primary mono min-w-0 flex-1 truncate" :title="item.subId">
              {{ item.subId }}
            </span>
            <UiButton
              variant="ghost"
              size="sm"
              class="st-sub-copy st-copy-compact shrink-0"
              :class="{ 'is-copied': isCopied(subIdCopyKey(item.subId)) }"
              :title="isCopied(subIdCopyKey(item.subId)) ? t('已复制订阅 ID') : t('复制订阅 ID')"
              :aria-label="isCopied(subIdCopyKey(item.subId)) ? t('已复制订阅 ID') : t('复制订阅 ID')"
              @click.stop="copyText(item.subId, subIdCopyKey(item.subId))"
            >
              <Check v-if="isCopied(subIdCopyKey(item.subId))" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied(subIdCopyKey(item.subId)) ? t("已复制") : t("复制") }}
            </UiButton>
          </div>
          <div
            v-if="item.domains.length > 0"
            class="st-table-secondary mono truncate"
            :title="item.domains.join(' · ')"
          >
            {{ item.domains.slice(0, 2).join(" · ") }}
          </div>
        </template>
        <template #cell-url="{ row: item }">
          <div v-if="item.subUrls.length > 0" class="min-w-0">
            <div class="flex min-w-0 items-center gap-1">
              <span
                class="mono min-w-0 flex-1 truncate text-[11.5px] leading-relaxed text-ink"
                :title="item.subUrls.join('\n')"
              >
                {{ firstUrl(item) }}
              </span>
              <UiButton
                variant="ghost"
                size="sm"
                class="st-copy-compact shrink-0"
                :class="{ 'is-copied': isCopied(subUrlCopyKey(item.subId, firstUrl(item))) }"
                :title="isCopied(subUrlCopyKey(item.subId, firstUrl(item))) ? t('已复制订阅地址') : t('复制订阅地址')"
                :aria-label="isCopied(subUrlCopyKey(item.subId, firstUrl(item))) ? t('已复制订阅地址') : t('复制订阅地址')"
                @click.stop="copyText(firstUrl(item), subUrlCopyKey(item.subId, firstUrl(item)))"
              >
                <Check v-if="isCopied(subUrlCopyKey(item.subId, firstUrl(item)))" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied(subUrlCopyKey(item.subId, firstUrl(item))) ? t("已复制") : t("复制") }}
              </UiButton>
            </div>
            <button
              v-if="item.subUrls.length > 1"
              type="button"
              class="st-table-link mt-0.5"
              :title="t('查看全部 {count} 个订阅地址', { count: item.subUrls.length })"
              @click.stop="openUrlDialog(item)"
            >
              {{ t("查看全部 {count} 个地址", { count: item.subUrls.length }) }}
            </button>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-requests="{ row: item }">{{ item.requests }}</template>
        <template #cell-nodes="{ row: item }">
          <span v-if="item.nodeCount != null" :title="t('最近一次可识别的订阅响应节点数量')">{{ item.nodeCount }}</span>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-traffic="{ row: item }">
          <template v-if="trafficInfo(item)">
            <div class="st-sub-traffic-text mono text-[11px] whitespace-nowrap text-ink-3">
              <span>{{ formatBytes(trafficInfo(item)!.used) }}</span>
              <span class="st-sub-traffic-sep"> / </span>
              <span class="st-sub-traffic-total">{{ formatBytes(trafficInfo(item)!.total) }}</span>
            </div>
            <div class="mt-1.5 flex items-center gap-1.5">
              <div class="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-sink">
                <div
                  class="h-full rounded-full transition-[width]"
                  :class="trafficTone(item)"
                  :style="{ width: trafficInfo(item)!.percent + '%' }"
                />
              </div>
              <span class="mono shrink-0 text-[11px] text-ink-3">{{ trafficInfo(item)!.percent }}%</span>
            </div>
          </template>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-expire="{ row: item }">
          <el-tag class="st-pill" :class="expiryMeta(item.expire).className">
            {{ expiryMeta(item.expire).label }}
          </el-tag>
        </template>
        <template #cell-lastSeen="{ row: item }">
          <span class="mono whitespace-nowrap" :title="formatTime(item.lastSeen)">{{ formatShortTime(item.lastSeen) }}</span>
        </template>
        <template #cell-actions="{ row: item }">
          <div class="st-table-cell-actions">
            <el-button
              class="st-el-icon-btn"
              :title="t('查看订阅详情')"
              :aria-label="t('查看订阅详情')"
              @click.stop="openDetail(item)"
            >
              <Eye class="h-3.5 w-3.5" />
            </el-button>
            <el-button
              class="st-el-icon-btn st-el-icon-btn--danger"
              :title="t('将该订阅 ID 加入黑名单')"
              :aria-label="t('将该订阅 ID 加入黑名单')"
              @click.stop="emit('quickBan', { type: 'sub_id', pattern: item.subId, reason: t('来自订阅统计') })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
            </el-button>
          </div>
        </template>
        <template #mobile="{ row: item }">
          <MobileCard clickable :aria-label="t('查看订阅详情')" @click="openDetail(item)">
            <template #title>
              <span class="st-mcard-primary break-all">{{ item.subId }}</span>
              <el-tag class="st-pill shrink-0" :class="expiryMeta(item.expire).className">
                {{ expiryMeta(item.expire).label }}
              </el-tag>
            </template>
            <template #aside>
              <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
            </template>
            <template #subtitle>
              <span class="block truncate" :title="item.domains.join(' · ') || firstUrl(item)">
                {{ item.domains.join(" · ") || firstUrl(item) || "—" }}
              </span>
            </template>
            <div v-if="trafficInfo(item)" class="st-mcard-progress">
              <div class="st-mcard-progress__head">
                <span class="mono text-ink-2">
                  {{ formatBytes(trafficInfo(item)!.used) }} / {{ formatBytes(trafficInfo(item)!.total) }}
                </span>
                <span class="mono">{{ trafficInfo(item)!.percent }}%</span>
              </div>
              <div class="st-mcard-progress__track">
                <span
                  class="st-mcard-progress__bar"
                  :class="trafficTone(item)"
                  :style="{ width: trafficInfo(item)!.percent + '%' }"
                />
              </div>
            </div>
            <span v-else class="text-[12px] text-ink-3">{{ t("无流量数据") }}</span>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">{{ t("请求") }} <span class="mono">{{ item.requests.toLocaleString() }}</span></span>
              <span class="st-mcard-facts__item">{{ t("节点") }} <span class="mono">{{ item.nodeCount ?? "—" }}</span></span>
              <span class="st-mcard-facts__item">{{ t("最近") }} <span class="mono">{{ formatShortTime(item.lastSeen) }}</span></span>
            </div>
            <template #footer>
              <div class="st-mcard-actions st-mcard-actions--end">
                <UiButton
                  variant="quiet"
                  size="sm"
                  :class="{ 'is-copied': isCopied(subIdCopyKey(item.subId)) }"
                  @click="copyText(item.subId, subIdCopyKey(item.subId))"
                >
                  <Check v-if="isCopied(subIdCopyKey(item.subId))" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  {{ isCopied(subIdCopyKey(item.subId)) ? t("已复制") : t("复制 ID") }}
                </UiButton>
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  @click="emit('quickBan', { type: 'sub_id', pattern: item.subId, reason: t('来自订阅统计') })"
                >
                  <ShieldBan class="h-3.5 w-3.5" />
                  {{ t("加入黑名单") }}
                </UiButton>
              </div>
            </template>
          </MobileCard>
        </template>
        <template #empty>
          <EmptyState :icon="Gauge" :title="emptyTitle" :description="emptyDesc" />
        </template>
      </DataTable>
      <UiPagination
        :total="filtered.length"
        :page="page"
        :page-size="pageSize"
        :unit="t('个订阅')"
        :disabled="loading"
        @update:page="page = $event"
        @update:page-size="onPageSizeChange"
      />
    </div>

    <UiDialog
      :open="urlDialogOpen"
      :title="t('订阅地址')"
      :description="urlDialogItem ? t('订阅 ID：{id} · 共 {count} 个地址', { id: urlDialogItem.subId, count: urlDialogItem.subUrls.length }) : undefined"
      size="xl"
      @update:open="(open) => (open ? (urlDialogOpen = true) : closeUrlDialog())"
      @closed="onUrlDialogClosed"
    >
      <div v-if="urlDialogItem" class="space-y-2.5">
        <div
          v-for="u in urlDialogItem.subUrls"
          :key="u"
          class="rounded-field border border-line bg-soft p-3"
        >
          <div class="mono break-all text-[11px] leading-relaxed text-ink">{{ u }}</div>
          <div class="mt-2 flex flex-wrap items-center gap-1">
            <UiButton
              @click="copyText(u, `url:${u}`)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem]"
              :class="{ 'is-copied': isCopied(`url:${u}`) }"
            >
              <Check v-if="isCopied(`url:${u}`)" class="h-3 w-3" />
              <Copy v-else class="h-3 w-3" />
              {{ isCopied(`url:${u}`) ? t("已复制") : t("复制地址") }}
            </UiButton>
            <UiButton
              @click="banUrlFromDialog(u)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem] hover:text-danger"
            >
              <ShieldBan class="h-3 w-3" /> {{ t("加入黑名单") }}
            </UiButton>
          </div>
        </div>
      </div>
    </UiDialog>

    <UiDialog
      :open="detailOpen"
      :title="t('订阅详情')"
      :description="detailItem ? t('订阅 ID：{id} · 最近请求 {time}', { id: detailItem.subId, time: formatFullTime(detailItem.lastSeen) }) : undefined"
      size="xl"
      @update:open="onDetailOpenChange"
      @closed="onDetailClosed"
    >
      <div v-if="detailItem" class="space-y-6 text-xs">
        <div class="flex flex-wrap items-center gap-2">
          <el-tag class="st-pill st-pill--dot st-pill--ok">{{ t("订阅响应") }}</el-tag>
          <el-tag class="st-pill">
            {{ t("请求") }} <span class="mono text-ink">{{ detailItem.requests.toLocaleString() }}</span> {{ t("次") }}
          </el-tag>
          <el-tag
            v-if="detailItem.nodeCount != null"
            class="st-pill"
            :title="t('最近一次可识别的订阅响应节点数量；旧日志或未知格式为空')"
          >
            {{ t("节点数") }} <span class="mono text-ink">{{ detailItem.nodeCount }}</span>
          </el-tag>
          <el-tag v-if="trafficInfo(detailItem)" class="st-pill">
            {{ t("流量") }}
            <span class="mono text-ink">
              {{ formatBytes(trafficInfo(detailItem)!.used) }} / {{ formatBytes(trafficInfo(detailItem)!.total) }}
            </span>
          </el-tag>
          <el-tag class="st-pill" :class="expiryMeta(detailItem.expire).className">
            {{ t("到期 {label}", { label: expiryMeta(detailItem.expire).label }) }}
          </el-tag>
          <el-tag class="st-pill">
            {{ t("首次") }} <span class="mono text-ink">{{ formatTime(detailItem.firstSeen) }}</span>
          </el-tag>
        </div>

        <div class="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div class="rounded-card border border-line bg-soft p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] text-ink-3">{{ t("节点数趋势") }}</span>
              <span v-if="nodeTrend.points.length" class="mono text-[11px] text-ink-2">
                {{ t("最新 {latest} · 最低 {min} / 最高 {max}", { latest: nodeTrend.latest, min: nodeTrend.min, max: nodeTrend.max }) }}
              </span>
              <span v-else class="text-[11px] text-ink-3">{{ t("暂无数据") }}</span>
            </div>
            <svg
              v-if="nodeTrend.points.length"
              viewBox="0 0 320 56"
              preserveAspectRatio="none"
              class="mt-2 h-14 w-full text-brand-text"
              role="img"
              :aria-label="t('节点数趋势')"
            >
              <line x1="4" y1="52" x2="316" y2="52" stroke="currentColor" stroke-opacity="0.15" />
              <polyline
                v-if="nodeTrend.points.length > 1"
                :points="nodeTrend.polyline"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                vector-effect="non-scaling-stroke"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
              <circle
                v-for="point in nodeTrend.points"
                :key="point.ts"
                :cx="point.x"
                :cy="point.y"
                r="2.4"
                fill="currentColor"
              />
            </svg>
            <p v-else class="mt-2 text-[11px] text-ink-3">{{ t("旧日志或无法识别的格式不记录节点数") }}</p>
          </div>
          <div class="rounded-card border border-line bg-soft p-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] text-ink-3">{{ t("流量使用趋势") }}</span>
              <span v-if="trafficTrend.points.length" class="mono text-[11px] text-ink-2">
                {{ t("最新 {latest}% · 最低 {min}% / 最高 {max}%", { latest: trafficTrend.latest, min: trafficTrend.min, max: trafficTrend.max }) }}
              </span>
              <span v-else class="text-[11px] text-ink-3">{{ t("暂无数据") }}</span>
            </div>
            <svg
              v-if="trafficTrend.points.length"
              viewBox="0 0 320 56"
              preserveAspectRatio="none"
              class="mt-2 h-14 w-full text-brand-text"
              role="img"
              :aria-label="t('流量使用趋势')"
            >
              <line x1="4" y1="52" x2="316" y2="52" stroke="currentColor" stroke-opacity="0.15" />
              <polyline
                v-if="trafficTrend.points.length > 1"
                :points="trafficTrend.polyline"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                vector-effect="non-scaling-stroke"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
              <circle
                v-for="point in trafficTrend.points"
                :key="point.ts"
                :cx="point.x"
                :cy="point.y"
                r="2.4"
                fill="currentColor"
              />
            </svg>
            <p v-else class="mt-2 text-[11px] text-ink-3">{{ t("上游返回 Subscription-UserInfo 后才记录流量") }}</p>
          </div>
        </div>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">{{ t("订阅快照（{count}）", { count: snapshots.length }) }}</p>
            <span class="text-[11px] text-ink-3">{{ t("自动保存可识别的订阅响应，相同内容会去重") }}</span>
          </div>
          <p v-if="snapshotsLoading && snapshots.length === 0" class="text-ink-3">{{ t("正在加载订阅快照...") }}</p>
          <p v-else-if="snapshotsError" class="text-danger">{{ t("加载订阅快照失败：{error}", { error: snapshotsError }) }}</p>
          <p v-else-if="snapshots.length === 0" class="text-ink-3">
            {{ t("暂无订阅快照。请先确认「设置 → 订阅快照」已开启，并且该订阅返回过可识别的响应。") }}
          </p>
          <template v-else>
            <div class="flex flex-wrap items-end gap-2">
              <div class="min-w-[240px] flex-1">
                <label class="st-label">{{ t("快照版本") }}</label>
                <UiSelect v-model="activeSnapshotValue" :options="snapshotOptions" :aria-label="t('订阅快照版本')" />
              </div>
              <div class="w-[190px] shrink-0">
                <label class="st-label">{{ t("对比基准") }}</label>
                <UiSelect
                  v-model="baselineValue"
                  :options="baselineOptions"
                  :disabled="!activeSnapshotSummary || snapshots.length < 2"
                  :aria-label="t('对比基准版本')"
                />
              </div>
              <UiButton
                v-if="activeSnapshotSummary"
                variant="quiet"
                size="sm"
                @click="downloadSnapshot(activeSnapshotSummary)"
              >
                <Download class="h-3.5 w-3.5" /> {{ t("下载原始响应") }}
              </UiButton>
              <UiButton
                v-if="activeSnapshotSummary"
                variant="danger-quiet"
                size="sm"
                :disabled="deletingSnapshot"
                @click="pendingDeleteSnapshot = activeSnapshotSummary"
              >
                <Trash2 class="h-3.5 w-3.5" /> {{ t("删除快照") }}
              </UiButton>
            </div>
            <div v-if="activeSnapshotSummary" class="rounded-card border border-line bg-soft p-3">
              <div class="flex flex-wrap items-center gap-2">
                <el-tag
                  class="st-pill st-pill--dot"
                  :class="snapshotParseMeta(activeSnapshotSummary.parseStatus).className"
                >
                  {{ snapshotParseMeta(activeSnapshotSummary.parseStatus).label }}
                </el-tag>
                <el-tag class="st-pill">{{ activeSnapshotSummary.parserFormat || "unknown" }}</el-tag>
                <el-tag class="st-pill">
                  {{ t("节点数") }} <span class="mono text-ink">{{ activeSnapshotSummary.nodeCount }}</span>
                </el-tag>
                <el-tag class="st-pill">
                  {{ t("原始 {original} · 存储 {stored}", { original: formatBytes(activeSnapshotSummary.originalBytes), stored: formatBytes(activeSnapshotSummary.storedBytes) }) }}
                </el-tag>
                <el-tag class="st-pill">{{ snapshotStorageLabel(activeSnapshotSummary) }}</el-tag>
                <el-tag class="st-pill">{{ t("出现 {count} 次", { count: activeSnapshotSummary.seenCount }) }}</el-tag>
                <el-tag class="st-pill">{{ t("格式 {target}", { target: activeSnapshotSummary.target || "—" }) }}</el-tag>
              </div>
              <p class="mt-2 text-[11px] text-ink-3">
                {{ t("首次保存 {created} · 最近出现 {lastSeen}", { created: formatFullTime(activeSnapshotSummary.createdAt), lastSeen: formatFullTime(activeSnapshotSummary.lastSeenAt) }) }}
                <template v-if="activeSnapshotSummary.backendName">{{ t(" · 后端 {name}", { name: activeSnapshotSummary.backendName }) }}</template>
                <template v-if="activeSnapshotSummary.subDomain">{{ t(" · 域名 {domain}", { domain: activeSnapshotSummary.subDomain }) }}</template>
              </p>
              <p v-if="activeSnapshotSummary.parserError" class="mt-2 text-[11px] text-warn">
                {{ activeSnapshotSummary.parserError }}
              </p>
            </div>
            <div v-if="snapshotDiffLoading" class="text-[11px] text-ink-3">{{ t("正在对比上一版本...") }}</div>
            <div
              v-else-if="snapshotDiffError"
              class="rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-warn"
            >
              {{ t("版本对比失败：{error}", { error: snapshotDiffError }) }}
            </div>
            <div v-else-if="snapshotDiff" class="min-w-0">
              <template v-if="snapshotDiff.available && snapshotDiff.base">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-[11px] font-medium text-ink">{{ t("版本对比") }}</span>
                  <el-tag class="st-pill st-pill--ok">{{ t("新增 {count}", { count: snapshotDiff.summary.added }) }}</el-tag>
                  <el-tag class="st-pill st-pill--danger">{{ t("移除 {count}", { count: snapshotDiff.summary.removed }) }}</el-tag>
                  <el-tag class="st-pill st-pill--warn">{{ t("变更 {count}", { count: snapshotDiff.summary.changed }) }}</el-tag>
                  <el-tag class="st-pill">{{ t("未变 {count}", { count: snapshotDiff.summary.unchanged }) }}</el-tag>
                  <span class="w-full break-words text-[11px] text-ink-3 sm:ml-auto sm:w-auto">
                    {{ t("基准 {time}{target}", { time: formatFullTime(snapshotDiff.base.createdAt), target: snapshotDiff.base.target ? " · " + snapshotDiff.base.target : "" }) }}
                  </span>
                </div>
                <p
                  v-if="snapshotDiff.summary.added + snapshotDiff.summary.removed + snapshotDiff.summary.changed === 0"
                  class="mt-2 text-[11px] text-ink-3"
                >
                  {{ t("节点列表与上一版本一致") }}
                </p>
                <div v-if="snapshotDiff.changed.length > 0" class="mt-2.5 space-y-1">
                  <p class="text-[11px] text-ink-3">{{ t("节点变更（{count}）", { count: snapshotDiff.changed.length }) }}</p>
                  <div class="st-nested-list max-h-40 space-y-1 overflow-auto pr-1">
                    <div
                      v-for="(change, index) in snapshotDiff.changed"
                      :key="'snapshot-change-' + index"
                      class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 rounded-field border border-line bg-soft px-2.5 py-1.5 text-[11px]"
                    >
                      <span class="font-medium text-ink">{{ change.after.name }}</span>
                      <span class="text-warn">{{ changeFieldsLabel(change.fields) }}</span>
                      <span class="mono min-w-0 break-all text-[11px] text-ink-3">{{ changeDetailText(change) }}</span>
                    </div>
                  </div>
                </div>
                <div v-if="snapshotDiff.added.length > 0" class="mt-2.5 space-y-1">
                  <p class="text-[11px] text-ok">{{ t("新增节点（{count}）", { count: snapshotDiff.added.length }) }}</p>
                  <div class="st-nested-list st-diff-list max-h-40 space-y-1 overflow-y-auto pr-1">
                    <div
                      v-for="(node, index) in snapshotDiff.added"
                      :key="'snapshot-added-' + index"
                      class="st-diff-node min-w-0 rounded-field border border-line bg-surface px-2.5 py-1.5 text-[11px] leading-relaxed"
                      :title="nodeChipTitle(node)"
                    >
                      <div class="break-words font-medium text-ink">{{ node.name }}</div>
                      <div class="mono mt-0.5 break-all text-[11px] text-ink-3">{{ node.protocol || "unknown" }} · {{ nodeEndpoint(node) }}</div>
                    </div>
                  </div>
                </div>
                <div v-if="snapshotDiff.removed.length > 0" class="mt-2.5 space-y-1">
                  <p class="text-[11px] text-danger">{{ t("移除节点（{count}）", { count: snapshotDiff.removed.length }) }}</p>
                  <div class="st-nested-list st-diff-list max-h-40 space-y-1 overflow-y-auto pr-1">
                    <div
                      v-for="(node, index) in snapshotDiff.removed"
                      :key="'snapshot-removed-' + index"
                      class="st-diff-node min-w-0 rounded-field border border-line bg-surface px-2.5 py-1.5 text-[11px] leading-relaxed"
                      :title="nodeChipTitle(node)"
                    >
                      <div class="break-words font-medium text-ink line-through decoration-danger/60">{{ node.name }}</div>
                      <div class="mono mt-0.5 break-all text-[11px] text-ink-3">{{ node.protocol || "unknown" }} · {{ nodeEndpoint(node) }}</div>
                    </div>
                  </div>
                </div>
              </template>
              <div v-else class="flex flex-wrap items-center gap-2">
                <span class="text-[11px] font-medium text-ink">{{ t("版本对比") }}</span>
                <span class="text-[11px] text-ink-3">{{ snapshotDiff.message || t("暂无更早版本可对比") }}</span>
              </div>
            </div>
            <div v-if="snapshotDetailLoading" class="text-ink-3">{{ t("正在加载节点列表...") }}</div>
            <div
              v-else-if="snapshotDetailError"
              class="rounded-field border border-line bg-soft px-3 py-2 text-danger"
            >
              {{ t("加载节点列表失败：{error}", { error: snapshotDetailError }) }}
            </div>
            <template v-else-if="snapshotDetail">
              <div
                v-if="snapshotDetail.nodes.length === 0"
                class="rounded-field border border-line bg-soft px-3 py-2 text-ink-3"
              >
                {{ t("没能从这份快照里解析出节点列表{error}，仍可下载原始响应查看完整内容。", { error: activeSnapshotSummary?.parserError ? t("：{error}", { error: activeSnapshotSummary.parserError }) : "" }) }}
              </div>
              <DataTable
                v-else
                class="st-table-frame rounded-card border border-line"
                :columns="snapshotNodeColumns"
                :rows="snapshotDetail.nodes"
                :row-key="(_row, index) => index"
                :label="t('快照节点列表')"
                :expanded-row-keys="expandedNodeIndex !== null ? [expandedNodeIndex] : []"
              >
                <template #cell-index="{ index }">{{ index + 1 }}</template>
                <template #cell-name="{ row }">{{ row.name }}</template>
                <template #cell-protocol="{ row }">
                  <el-tag class="st-pill">{{ row.protocol || "unknown" }}</el-tag>
                </template>
                <template #cell-server="{ row }">{{ row.server || "—" }}</template>
                <template #cell-port="{ row }">{{ row.port ?? "—" }}</template>
                <template #cell-actions="{ row: node, index }">
                  <UiButton
                    variant="ghost"
                    size="sm"
                    class="h-7 px-2 text-[0.72rem]"
                    @click="toggleNodeDetail(index)"
                  >
                    {{ expandedNodeIndex === index ? t("收起") : t("查看") }}
                  </UiButton>
                </template>
                <template #expanded="{ row: node }">
                  <UiScrollArea as="pre" axis="both" class="mono max-h-48 whitespace-pre-wrap break-all px-3 py-2 text-[11px] leading-relaxed text-ink-2">{{ formatNodeDetail(node) }}</UiScrollArea>
                </template>
                <template #mobile="{ row: node, index }">
                  <MobileCard compact>
                    <template #title>
                      <span class="min-w-0 break-words">{{ node.name }}</span>
                    </template>
                    <template #subtitle>
                      <span class="mono">{{ node.protocol || "unknown" }} · {{ nodeEndpoint(node) }}</span>
                    </template>
                    <template #aside>
                      <UiButton
                        variant="quiet"
                        size="sm"
                        class="shrink-0 px-2"
                        :aria-expanded="expandedNodeIndex === index"
                        @click="toggleNodeDetail(index)"
                      >
                        {{ expandedNodeIndex === index ? t("收起") : t("详情") }}
                        <ChevronRight
                          class="h-3.5 w-3.5 transition-transform"
                          :class="{ 'rotate-90': expandedNodeIndex === index }"
                          aria-hidden="true"
                        />
                      </UiButton>
                    </template>
                    <UiScrollArea
                      v-if="expandedNodeIndex === index"
                      as="pre"
                      axis="both"
                      class="mono max-h-48 whitespace-pre-wrap break-all rounded-field border border-line bg-soft px-3 py-2 text-[11px] leading-relaxed text-ink-2"
                    >{{ formatNodeDetail(node) }}</UiScrollArea>
                  </MobileCard>
                </template>
              </DataTable>
            </template>
          </template>
        </section>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">{{ t("最近请求（{count}）", { count: detailLogs.length }) }}</p>
            <span class="text-[11px] text-ink-3">{{ t("点击切换下方详情，最多显示最近 50 条") }}</span>
          </div>
          <p v-if="detailLogsLoading && detailLogs.length === 0" class="text-ink-3">{{ t("正在加载最近请求...") }}</p>
          <p v-else-if="detailLogsError" class="text-danger">{{ t("加载最近请求失败：{error}", { error: detailLogsError }) }}</p>
          <p v-else-if="detailLogs.length === 0" class="text-ink-3">{{ t("暂无更多历史请求") }}</p>
          <DataTable
            v-else
            class="st-table-frame rounded-card border border-line"
            :columns="recentLogColumns"
            :rows="detailLogs"
            :row-key="(row) => row.id"
            :label="t('最近请求')"
            clickable-rows
            :row-class="(row) => (detailActiveId === row.id ? 'bg-soft' : '')"
            @row-click="selectDetailLog"
          >
            <template #cell-time="{ row }">
              <span class="sm:hidden">{{ formatClock(row.ts) }}</span>
              <span class="hidden sm:inline">{{ formatFullTime(row.ts) }}</span>
            </template>
            <template #cell-result="{ row }">
              <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                {{ ACTION_META[row.action].label }}
                <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
              </el-tag>
            </template>
            <template #cell-nodes="{ row }">{{ row.nodeCount != null ? row.nodeCount : "—" }}</template>
            <template #cell-traffic="{ row }">
              <span class="hidden sm:inline">{{ logTrafficSummary(row) }}</span>
              <span class="sm:hidden">{{ logTrafficSummary(row, true) }}</span>
            </template>
            <template #cell-latency="{ row }">{{ row.latencyMs }} ms</template>
            <template #mobile="{ row }">
              <MobileCard
                compact
                clickable
                :active="detailActiveId === row.id"
                :aria-label="t('查看请求日志 {id}', { id: row.id })"
                @click="selectDetailLog(row)"
              >
                <template #title>
                  <span class="mono text-[12px] font-medium text-ink-3">{{ formatTime(row.ts) }}</span>
                  <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                    {{ ACTION_META[row.action].label }}
                    <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
                  </el-tag>
                </template>
                <template #aside>
                  <span v-if="detailActiveId === row.id" class="text-[11px] font-medium text-brand-text">{{ t("查看中") }}</span>
                  <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
                </template>
                <div class="st-mcard-facts">
                  <span class="st-mcard-facts__item">{{ t("节点") }} <span class="mono">{{ row.nodeCount != null ? row.nodeCount : "—" }}</span></span>
                  <span class="st-mcard-facts__item">{{ t("流量") }} <span class="mono">{{ logTrafficSummary(row, true) }}</span></span>
                  <span class="st-mcard-facts__item">{{ t("耗时") }} <span class="mono">{{ row.latencyMs }} ms</span></span>
                </div>
              </MobileCard>
            </template>
          </DataTable>
        </section>

        <section class="space-y-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="st-rule-title">{{ t("请求详情") }}</p>
            <span v-if="detailLog" class="mono text-[11px] text-ink-3">
              {{ t("日志 #{id} · {time}", { id: detailLog.id, time: formatFullTime(detailLog.ts) }) }}
            </span>
          </div>
          <p v-if="detailLoading" class="text-ink-3">{{ t("正在加载请求详情...") }}</p>
          <div
            v-else-if="detailError"
            class="rounded-field border border-line bg-soft px-3 py-2 text-danger"
          >
            {{ t("加载请求详情失败：{error}", { error: detailError }) }}
          </div>
          <RequestLogDetail
            v-else-if="detailLog"
            :log="detailLog"
            @quick-ban="banFromDetail"
            @notify="forwardNotify"
          />
        </section>
      </div>
      <template #footer>
        <div class="flex w-full flex-wrap items-center justify-between gap-2">
          <UiButton
            variant="danger-quiet"
            size="sm"
            @click="detailItem && banFromDetail({ type: 'sub_id', pattern: detailItem.subId, reason: t('来自订阅统计') })"
          >
            <ShieldBan class="h-3.5 w-3.5" />
            {{ t("加入黑名单") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="closeDetail">{{ t("关闭") }}</UiButton>
        </div>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDeleteSnapshot !== null"
      :title="t('删除订阅快照')"
      :message="deleteSnapshotMessage"
      :confirm-label="t('删除快照')"
      :loading="deletingSnapshot"
      @update:open="(open) => !open && (pendingDeleteSnapshot = null)"
      @confirm="confirmDeleteSnapshot"
    />
    </template>
  </div>
</template>
