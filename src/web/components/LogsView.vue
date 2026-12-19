<script setup lang="ts">
import type { BlacklistType, RequestLogRecord } from "@shared/types";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  Radio,
  RefreshCw,
  Search,
  ShieldBan,
  Trash2,
  X,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { ACTION_META, formatBytes, formatExpireUnix, formatFullTime, formatTime } from "../format";

const props = defineProps<{
  presetFilter?: { ip?: string; domain?: string; subId?: string; target?: string } | null;
}>();

const emit = defineEmits<{
  consumePreset: [];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const filters = reactive({
  q: "",
  ip: "",
  subId: "",
  domain: "",
  target: "",
  action: "",
});

const items = ref<RequestLogRecord[]>([]);
const total = ref(0);
const page = ref(1);
const pageSize = 30;
const loading = ref(false);
const selected = ref<RequestLogRecord | null>(null);
const liveEnabled = ref(true);
const sseConnected = ref(false);
let eventSource: EventSource | null = null;

const totalPages = computed(() => Math.max(1, Math.ceil(total.value / pageSize)));

async function fetchLogs(targetPage = page.value) {
  loading.value = true;
  page.value = targetPage;
  try {
    const res = await api.logs({
      q: filters.q,
      ip: filters.ip,
      subId: filters.subId,
      domain: filters.domain,
      target: filters.target,
      action: filters.action,
      page: page.value,
      pageSize,
    });
    items.value = res.items;
    total.value = res.total;
  } catch (err) {
    emit("notify", `加载日志失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    loading.value = false;
  }
}

function resetFilters() {
  filters.q = "";
  filters.ip = "";
  filters.subId = "";
  filters.domain = "";
  filters.target = "";
  filters.action = "";
  fetchLogs(1);
}

function matchesCurrentFilter(log: RequestLogRecord): boolean {
  if (filters.ip && !log.clientIp.includes(filters.ip.trim())) return false;
  if (filters.subId && !log.subIds.some((id) => id.includes(filters.subId.trim()))) return false;
  if (filters.domain && !log.subDomains.some((d) => d.includes(filters.domain.trim().toLowerCase()))) return false;
  if (filters.target && log.target !== filters.target.trim().toLowerCase()) return false;
  if (filters.action && log.action !== filters.action) return false;
  if (filters.q) {
    const q = filters.q.trim().toLowerCase();
    const hay = [
      log.clientIp,
      log.userAgent,
      log.configUrl,
      ...log.subIds,
      ...log.subUrls,
      ...log.subDomains,
    ]
      .join(" ")
      .toLowerCase();
    if (!hay.includes(q)) return false;
  }
  return true;
}

function connectSse() {
  disconnectSse();
  if (!liveEnabled.value) return;
  eventSource = new EventSource("/api/admin/events", { withCredentials: true });
  eventSource.onopen = () => {
    sseConnected.value = true;
  };
  eventSource.onerror = () => {
    sseConnected.value = false;
  };
  eventSource.addEventListener("log", (ev) => {
    try {
      const log = JSON.parse((ev as MessageEvent<string>).data) as RequestLogRecord;
      if (page.value === 1 && matchesCurrentFilter(log)) {
        items.value = [log, ...items.value].slice(0, pageSize);
        total.value += 1;
      }
    } catch {
      // ignore malformed SSE payload
    }
  });
}

function disconnectSse() {
  if (eventSource) {
    eventSource.close();
    eventSource = null;
  }
  sseConnected.value = false;
}

watch(liveEnabled, () => {
  if (liveEnabled.value) connectSse();
  else disconnectSse();
});

watch(
  () => props.presetFilter,
  (preset) => {
    if (!preset) return;
    filters.q = "";
    filters.ip = preset.ip ?? "";
    filters.subId = preset.subId ?? "";
    filters.domain = preset.domain ?? "";
    filters.target = preset.target ?? "";
    filters.action = "";
    emit("consumePreset");
    fetchLogs(1);
  },
  { immediate: true },
);

async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    emit("notify", "已复制到剪贴板", "ok");
  } catch {
    emit("notify", "复制失败，请手动选中复制", "err");
  }
}

async function clearOldLogs() {
  if (!window.confirm("确认清空全部历史请求日志吗？此操作不可恢复。")) return;
  try {
    const res = await api.pruneLogs();
    emit("notify", `已清空 ${res.deleted} 条日志`, "ok");
    selected.value = null;
    fetchLogs(1);
  } catch (err) {
    emit("notify", `清空失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  }
}

function downloadExport(format: "csv" | "json") {
  const href = api.exportLogsUrl(
    {
      q: filters.q,
      ip: filters.ip,
      subId: filters.subId,
      domain: filters.domain,
      target: filters.target,
      action: filters.action,
    },
    format,
  );
  window.open(href, "_blank");
}

onMounted(() => {
  if (!props.presetFilter) {
    fetchLogs(1);
  }
  connectSse();
});

onBeforeUnmount(() => {
  disconnectSse();
});
</script>

<template>
  <div class="space-y-4">
    <!-- Header -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-main text-lg font-semibold tracking-tight">请求审计日志</h2>
        <p class="text-dim text-xs">查看请求 IP、订阅 ID、上游订阅地址及黑名单命中详情</p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition"
          :class="
            liveEnabled
              ? 'border-emerald-500/35 bg-emerald-500/10 text-emerald-600 dark:text-emerald-400'
              : 'border-line text-sub'
          "
          @click="liveEnabled = !liveEnabled"
        >
          <Radio class="h-3.5 w-3.5" :class="{ 'animate-pulse': liveEnabled && sseConnected }" />
          {{ liveEnabled ? (sseConnected ? "实时推送中" : "连接中...") : "实时推送已暂停" }}
        </button>

        <button
          type="button"
          class="panel text-sub hover:text-main inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition"
          @click="downloadExport('csv')"
        >
          <Download class="h-3.5 w-3.5" />
          导出 CSV
        </button>

        <button
          type="button"
          class="panel text-sub hover:text-rose-500 inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition"
          @click="clearOldLogs"
        >
          <Trash2 class="h-3.5 w-3.5" />
          清空
        </button>

        <button
          type="button"
          class="panel text-sub hover:text-main inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition"
          @click="fetchLogs(page)"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          刷新
        </button>
      </div>
    </div>

    <!-- Filters -->
    <form class="panel grid grid-cols-1 gap-2.5 rounded-xl p-3 sm:grid-cols-2 lg:grid-cols-6" @submit.prevent="fetchLogs(1)">
      <div class="relative lg:col-span-2">
        <Search class="text-dim absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2" />
        <input
          v-model="filters.q"
          type="text"
          placeholder="搜索 IP / 订阅 URL / 订阅 ID / UA"
          class="subtle-bg text-main w-full rounded-lg py-1.5 pr-3 pl-8 text-xs outline-none focus:ring-1 focus:ring-sky-500"
        />
      </div>
      <input
        v-model="filters.ip"
        type="text"
        placeholder="客户端 IP"
        class="subtle-bg mono text-main w-full rounded-lg px-3 py-1.5 text-xs outline-none focus:ring-1 focus:ring-sky-500"
      />
      <input
        v-model="filters.subId"
        type="text"
        placeholder="订阅 ID"
        class="subtle-bg mono text-main w-full rounded-lg px-3 py-1.5 text-xs outline-none focus:ring-1 focus:ring-sky-500"
      />
      <select
        v-model="filters.action"
        class="subtle-bg text-main w-full rounded-lg px-2.5 py-1.5 text-xs outline-none focus:ring-1 focus:ring-sky-500"
      >
        <option value="">全部动作</option>
        <option value="allow">放行</option>
        <option value="block">黑名单拦截</option>
        <option value="ratelimit">频率限制</option>
        <option value="error">上游异常</option>
      </select>
      <div class="flex items-center gap-2">
        <button
          type="submit"
          class="flex-1 rounded-lg bg-sky-600 px-3 py-1.5 text-xs font-medium text-white transition hover:bg-sky-500"
        >
          筛选
        </button>
        <button
          type="button"
          class="border-line text-sub hover:text-main rounded-lg border px-2.5 py-1.5 text-xs transition"
          @click="resetFilters"
        >
          重置
        </button>
      </div>
    </form>

    <!-- Table -->
    <div class="panel overflow-hidden rounded-xl">
      <div class="overflow-x-auto">
        <table class="w-full min-w-[900px] text-left text-xs">
          <thead class="subtle-bg text-dim border-b border-line">
            <tr>
              <th class="px-4 py-2.5 font-medium">时间</th>
              <th class="px-4 py-2.5 font-medium">请求 IP</th>
              <th class="px-4 py-2.5 font-medium">状态</th>
              <th class="px-4 py-2.5 font-medium">订阅 ID</th>
              <th class="px-4 py-2.5 font-medium">订阅地址 / 域名</th>
              <th class="px-4 py-2.5 font-medium">格式</th>
              <th class="px-4 py-2.5 text-right font-medium">耗时</th>
              <th class="px-4 py-2.5 text-right font-medium">快捷操作</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-200/70 dark:divide-slate-800/80">
            <tr
              v-for="row in items"
              :key="row.id"
              class="hover:bg-slate-500/5 cursor-pointer transition"
              @click="selected = row"
            >
              <td class="mono text-dim whitespace-nowrap px-4 py-2.5">{{ formatTime(row.ts) }}</td>
              <td class="mono text-main whitespace-nowrap px-4 py-2.5 font-medium">{{ row.clientIp }}</td>
              <td class="whitespace-nowrap px-4 py-2.5">
                <span
                  class="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium"
                  :class="ACTION_META[row.action].className"
                >
                  {{ ACTION_META[row.action].label }}
                  <span class="mono opacity-80">{{ row.statusCode }}</span>
                </span>
              </td>
              <td class="max-w-[160px] px-4 py-2.5">
                <div v-if="row.subIds.length > 0" class="flex flex-wrap gap-1">
                  <span
                    v-for="id in row.subIds.slice(0, 2)"
                    :key="id"
                    class="mono subtle-bg text-main max-w-[140px] truncate rounded px-1.5 py-0.5 text-[11px]"
                  >
                    {{ id }}
                  </span>
                  <span v-if="row.subIds.length > 2" class="text-dim text-[11px]">+{{ row.subIds.length - 2 }}</span>
                </div>
                <span v-else class="text-dim">—</span>
              </td>
              <td class="max-w-[290px] px-4 py-2.5">
                <div v-if="row.subUrls.length > 0" class="truncate">
                  <span class="mono text-main">{{ row.subDomains[0] || row.subUrls[0] }}</span>
                  <span v-if="row.subUrls.length > 1" class="text-dim ml-1">等 {{ row.subUrls.length }} 条</span>
                  <div class="mono text-dim truncate text-[11px]">{{ row.subUrls[0] }}</div>
                </div>
                <span v-else class="mono text-dim">{{ row.path }}</span>
              </td>
              <td class="mono text-sub whitespace-nowrap px-4 py-2.5">{{ row.target || "—" }}</td>
              <td class="mono text-dim whitespace-nowrap px-4 py-2.5 text-right">{{ row.latencyMs }} ms</td>
              <td class="whitespace-nowrap px-4 py-2.5 text-right" @click.stop>
                <button
                  type="button"
                  title="拉黑该 IP"
                  class="text-dim hover:bg-rose-500/10 hover:text-rose-500 rounded-md p-1.5 transition"
                  @click="emit('quickBan', { type: 'ip', pattern: row.clientIp, reason: `来自日志 #${row.id}` })"
                >
                  <ShieldBan class="h-3.5 w-3.5" />
                </button>
              </td>
            </tr>
            <tr v-if="!loading && items.length === 0">
              <td colspan="8" class="text-dim py-12 text-center text-sm">
                暂无匹配的请求日志
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <!-- Pagination -->
      <div class="flex items-center justify-between border-t border-line px-4 py-2.5 text-xs">
        <span class="text-dim">共 <strong class="mono text-main">{{ total }}</strong> 条记录</span>
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="border-line text-sub hover:text-main inline-flex items-center rounded-md border p-1 transition disabled:opacity-40"
            :disabled="page <= 1"
            @click="fetchLogs(page - 1)"
          >
            <ChevronLeft class="h-3.5 w-3.5" />
          </button>
          <span class="mono text-sub">{{ page }} / {{ totalPages }}</span>
          <button
            type="button"
            class="border-line text-sub hover:text-main inline-flex items-center rounded-md border p-1 transition disabled:opacity-40"
            :disabled="page >= totalPages"
            @click="fetchLogs(page + 1)"
          >
            <ChevronRight class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </div>

    <!-- Detail Drawer -->
    <Teleport to="body">
      <div
        v-if="selected"
        class="fixed inset-0 z-50 flex justify-end bg-slate-950/50 backdrop-blur-xs"
        @click.self="selected = null"
      >
        <div class="panel flex h-full w-full max-w-xl flex-col shadow-2xl">
          <div class="flex items-center justify-between border-b border-line px-5 py-4">
            <div>
              <h3 class="text-main text-base font-semibold">请求详情 #{{ selected.id }}</h3>
              <p class="mono text-dim text-xs">{{ formatFullTime(selected.ts) }}</p>
            </div>
            <button
              type="button"
              class="text-dim hover:text-main rounded-lg p-1.5 transition"
              @click="selected = null"
            >
              <X class="h-4.5 w-4.5" />
            </button>
          </div>

          <div class="flex-1 space-y-5 overflow-y-auto p-5 text-xs">
            <!-- Status & Quick Ban -->
            <div class="flex flex-wrap items-center gap-2">
              <span
                class="inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs font-medium"
                :class="ACTION_META[selected.action].className"
              >
                {{ ACTION_META[selected.action].label }} ({{ selected.statusCode }})
              </span>
              <span class="subtle-bg mono text-sub rounded-md px-2 py-1">{{ selected.latencyMs }} ms</span>
              <span class="subtle-bg mono text-sub rounded-md px-2 py-1">{{ formatBytes(selected.responseBytes) }}</span>
              <button
                type="button"
                class="ml-auto inline-flex items-center gap-1 rounded-md border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 font-medium text-rose-600 dark:text-rose-400 transition hover:bg-rose-500/20"
                @click="emit('quickBan', { type: 'ip', pattern: selected.clientIp, reason: `来自日志 #${selected.id}` })"
              >
                <ShieldBan class="h-3.5 w-3.5" />
                拉黑 IP
              </button>
            </div>

            <!-- Matched rule -->
            <div v-if="selected.matchedRuleValue" class="rounded-lg border border-rose-500/25 bg-rose-500/10 p-3">
              <div class="font-medium text-rose-600 dark:text-rose-400">命中黑名单规则 #{{ selected.matchedRuleId }}</div>
              <div class="mono text-main mt-1">
                [{{ selected.matchedRuleType }}] {{ selected.matchedRuleValue }}
              </div>
            </div>

            <!-- Basic Info -->
            <div class="subtle-bg space-y-2 rounded-xl p-3.5">
              <div class="flex items-start justify-between gap-3">
                <span class="text-dim shrink-0">客户端 IP</span>
                <span class="mono text-main break-all">{{ selected.clientIp }}</span>
              </div>
              <div class="flex items-start justify-between gap-3">
                <span class="text-dim shrink-0">请求路径</span>
                <span class="mono text-main">{{ selected.method }} {{ selected.path }}</span>
              </div>
              <div class="flex items-start justify-between gap-3">
                <span class="text-dim shrink-0">目标格式</span>
                <span class="mono text-main">{{ selected.target || "—" }}</span>
              </div>
              <div class="flex items-start justify-between gap-3">
                <span class="text-dim shrink-0">User-Agent</span>
                <span class="mono text-main text-right break-all">{{ selected.userAgent || "—" }}</span>
              </div>
            </div>

            <!-- Sub IDs -->
            <div>
              <div class="text-sub mb-2 font-medium">提取到的订阅 ID（{{ selected.subIds.length }}）</div>
              <div v-if="selected.subIds.length > 0" class="space-y-1.5">
                <div
                  v-for="id in selected.subIds"
                  :key="id"
                  class="subtle-bg flex items-center justify-between gap-2 rounded-lg px-3 py-2"
                >
                  <span class="mono text-main break-all">{{ id }}</span>
                  <div class="flex shrink-0 items-center gap-1">
                    <button type="button" class="text-dim hover:text-main p-1" @click="copyText(id)">
                      <Copy class="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      class="text-dim hover:text-rose-500 p-1"
                      title="拉黑该订阅 ID"
                      @click="emit('quickBan', { type: 'sub_id', pattern: id, reason: `来自日志 #${selected.id}` })"
                    >
                      <ShieldBan class="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              </div>
              <p v-else class="text-dim">未提取到订阅 ID（可在「设置」中调整提取参数或正则）</p>
            </div>

            <!-- Sub URLs -->
            <div>
              <div class="text-sub mb-2 font-medium">上游订阅地址（{{ selected.subUrls.length }}）</div>
              <div v-if="selected.subUrls.length > 0" class="space-y-2">
                <div
                  v-for="u in selected.subUrls"
                  :key="u"
                  class="subtle-bg rounded-lg p-3"
                >
                  <div class="mono text-main break-all">{{ u }}</div>
                  <div class="mt-2 flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      class="text-dim hover:text-main inline-flex items-center gap-1"
                      @click="copyText(u)"
                    >
                      <Copy class="h-3 w-3" /> 复制 URL
                    </button>
                    <button
                      type="button"
                      class="text-dim hover:text-rose-500 inline-flex items-center gap-1"
                      @click="emit('quickBan', { type: 'url', pattern: u, reason: `来自日志 #${selected.id}` })"
                    >
                      <ShieldBan class="h-3 w-3" /> 拉黑该 URL
                    </button>
                  </div>
                </div>
              </div>
              <p v-else class="text-dim">无订阅 URL 参数</p>
            </div>

            <!-- Domains -->
            <div v-if="selected.subDomains.length > 0">
              <div class="text-sub mb-2 font-medium">订阅域名</div>
              <div class="flex flex-wrap gap-1.5">
                <button
                  v-for="d in selected.subDomains"
                  :key="d"
                  type="button"
                  class="subtle-bg mono text-main hover:border-rose-500/40 hover:text-rose-500 inline-flex items-center gap-1.5 rounded-md border border-transparent px-2.5 py-1 transition"
                  title="点击拉黑该域名"
                  @click="emit('quickBan', { type: 'domain', pattern: d, reason: `来自日志 #${selected.id}` })"
                >
                  {{ d }}
                  <ShieldBan class="h-3 w-3 opacity-70" />
                </button>
              </div>
            </div>

            <!-- Remote Config -->
            <div v-if="selected.configUrl">
              <div class="text-sub mb-1.5 font-medium">远程配置（config）</div>
              <div class="subtle-bg mono text-main break-all rounded-lg p-3">{{ selected.configUrl }}</div>
            </div>

            <!-- Subscription Userinfo -->
            <div v-if="selected.userinfo">
              <div class="text-sub mb-1.5 font-medium">上游流量信息（Subscription-Userinfo）</div>
              <div class="subtle-bg grid grid-cols-2 gap-2 rounded-lg p-3">
                <div>上传：<span class="mono text-main">{{ formatBytes(selected.userinfo.upload ?? 0) }}</span></div>
                <div>下载：<span class="mono text-main">{{ formatBytes(selected.userinfo.download ?? 0) }}</span></div>
                <div>总量：<span class="mono text-main">{{ formatBytes(selected.userinfo.total ?? 0) }}</span></div>
                <div>到期：<span class="mono text-main">{{ formatExpireUnix(selected.userinfo.expire) }}</span></div>
              </div>
            </div>

            <!-- Error message -->
            <div v-if="selected.errorMessage">
              <div class="text-sub mb-1.5 font-medium">响应/错误摘要</div>
              <pre class="mono rounded-lg bg-rose-500/10 p-3 text-[11px] whitespace-pre-wrap break-all text-rose-600 dark:text-rose-400">{{ selected.errorMessage }}</pre>
            </div>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
