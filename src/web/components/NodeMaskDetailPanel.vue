<script setup lang="ts">
import type { NodeMaskDetailSummary, NodeMaskTaskDetail } from "@shared/types";
import {
  AlertTriangle,
  CheckCircle2,
  Clock3,
  RefreshCw,
  ShieldCheck,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import UiButton from "./ui/UiButton.vue";

const props = withDefaults(
  defineProps<{
    details?: NodeMaskTaskDetail[];
    summary?: NodeMaskDetailSummary | null;
    status?: string;
    loading?: boolean;
    error?: string;
  }>(),
  {
    details: () => [],
    summary: null,
    status: "success",
    loading: false,
    error: "",
  },
);

const emit = defineEmits<{ retry: [] }>();

const KIND_ORDER = ["host", "port", "path", "uuid", "credential"] as const;
const KIND_META: Record<string, { label: string; tone: string }> = {
  host: { label: "主机", tone: "blue" },
  port: { label: "端口", tone: "amber" },
  path: { label: "路径", tone: "violet" },
  uuid: { label: "UUID", tone: "cyan" },
  credential: { label: "凭据", tone: "rose" },
};

const EMPTY_SUMMARY: NodeMaskDetailSummary = {
  uniqueValues: 0,
  storedValues: 0,
  truncated: false,
  hosts: 0,
  ports: 0,
  paths: 0,
  uuids: 0,
  credentials: 0,
  callbacks: 0,
  replacedTotal: 0,
  usedValues: 0,
  verified: false,
};

const summary = computed(() => props.summary ?? EMPTY_SUMMARY);
const details = computed(() => props.details ?? []);
const isPending = computed(() => props.status === "running");
const isFailed = computed(() => props.status === "failed");

const kindCounts = computed(() => {
  const counts: Record<string, number> = {};
  for (const item of details.value) {
    counts[item.kind] = (counts[item.kind] ?? 0) + 1;
  }
  return counts;
});

const kindTabs = computed(() => {
  const tabs = [{ key: "all", label: "全部", count: details.value.length, tone: "all" }];
  const known: readonly string[] = KIND_ORDER;
  for (const kind of KIND_ORDER) {
    const count = kindCounts.value[kind] ?? 0;
    if (count <= 0) continue;
    const meta = KIND_META[kind];
    tabs.push({
      key: kind,
      label: meta?.label ?? kind,
      count,
      tone: meta?.tone ?? "blue",
    });
  }
  for (const [kind, count] of Object.entries(kindCounts.value)) {
    if (known.includes(kind) || count <= 0) continue;
    tabs.push({ key: kind, label: kind, count, tone: "blue" });
  }
  return tabs;
});

const activeKind = ref("all");
const onlyUnrestored = ref(false);
const unrestoredCount = computed(
  () => details.value.filter((item) => item.restored === 0).length,
);
const canFilterUnrestored = computed(
  () => !isPending.value && !isFailed.value && unrestoredCount.value > 0,
);

watch(kindTabs, (tabs) => {
  if (!tabs.some((tab) => tab.key === activeKind.value)) activeKind.value = "all";
});
watch(canFilterUnrestored, (can) => {
  if (!can) onlyUnrestored.value = false;
});

const filteredDetails = computed(() => {
  let items = details.value;
  if (activeKind.value !== "all") {
    items = items.filter((item) => item.kind === activeKind.value);
  }
  if (onlyUnrestored.value) {
    items = items.filter((item) => item.restored === 0);
  }
  return items;
});

const verify = computed(() => {
  const s = summary.value;
  if (isPending.value) {
    return {
      tone: "pending",
      icon: Clock3,
      title: "等待后端响应后执行还原校验",
      desc: "假订阅已生成并交给后端；响应回来后逐个替换占位符，并检查是否残留假标记、假凭据或假回调地址。",
      badge: "待还原",
    };
  }
  if (isFailed.value) {
    return {
      tone: s.verified ? "ok" : "danger",
      icon: s.verified ? ShieldCheck : AlertTriangle,
      title: s.verified ? "还原校验通过" : "任务失败，未完成还原校验",
      desc: s.verified
        ? "已还原响应中的占位符且未发现残留假值。"
        : "任务在脱敏或转换阶段失败，已拒绝请求并清理假订阅，不会回退真实订阅。",
      badge: s.verified ? "校验通过" : "未校验",
    };
  }
  if (s.verified) {
    return {
      tone: "ok",
      icon: ShieldCheck,
      title: "还原校验通过",
      desc: "响应中的假占位符已全部还原为真实值，未残留假标记、假 UUID 或假回调凭据。",
      badge: "校验通过",
    };
  }
  return {
    tone: "warn",
    icon: AlertTriangle,
    title: "还原校验未完成",
    desc: "后端响应未通过还原校验或未执行还原，请结合阶段记录排查。",
    badge: "未校验",
  };
});

const statItems = computed(() => {
  const s = summary.value;
  const pending = isPending.value;
  return [
    {
      label: "唯一脱敏值",
      value: String(s.uniqueValues),
      hint:
        s.storedValues < s.uniqueValues
          ? "明细已记录 " + String(s.storedValues) + " 项"
          : "本次涉及的真实值",
    },
    {
      label: "还原替换",
      value: pending ? "—" : String(s.replacedTotal) + " 处",
      hint: pending ? "等待后端返回" : "响应中替换的总次数",
    },
    {
      label: "已还原值",
      value: pending ? "—" : String(s.usedValues) + " 个",
      hint: pending ? "等待后端返回" : "至少还原一次的占位符",
    },
    {
      label: "回调还原",
      value: pending ? "—" : String(s.callbacks) + " 次",
      hint: pending ? "等待后端返回" : "后端回调地址的还原",
    },
  ];
});

function kindLabel(kind: string): string {
  return KIND_META[kind]?.label ?? kind;
}

function kindTone(kind: string): string {
  return KIND_META[kind]?.tone ?? "blue";
}

function toggleOnlyUnrestored() {
  onlyUnrestored.value = !onlyUnrestored.value;
  if (onlyUnrestored.value) activeKind.value = "all";
}
</script>

<template>
  <section class="nm-dp" aria-label="脱敏明细与还原校验">
    <header class="nm-dp-head">
      <div class="nm-dp-title">
        <ShieldCheck class="h-3.5 w-3.5" />
        <span>脱敏明细与还原校验</span>
      </div>
      <span class="nm-dp-safe">仅含假占位符，不含真实值</span>
    </header>

    <div class="nm-dp-verify" :class="'is-' + verify.tone" role="status">
      <span class="nm-dp-verify-icon">
        <component :is="verify.icon" class="h-4 w-4" />
      </span>
      <div class="nm-dp-verify-copy">
        <p class="nm-dp-verify-title">{{ verify.title }}</p>
        <p class="nm-dp-verify-desc">{{ verify.desc }}</p>
      </div>
      <span class="nm-dp-verify-badge">{{ verify.badge }}</span>
    </div>

    <dl class="nm-dp-stats">
      <div v-for="item in statItems" :key="item.label" class="nm-dp-stat">
        <dt class="nm-dp-stat-label">{{ item.label }}</dt>
        <dd class="nm-dp-stat-value mono">{{ item.value }}</dd>
        <dd class="nm-dp-stat-hint">{{ item.hint }}</dd>
      </div>
    </dl>

    <div v-if="loading" class="nm-dp-state">
      <span class="st-spinner"></span>
      <span>正在读取脱敏明细…</span>
    </div>

    <div v-else-if="error" class="nm-dp-state is-error" role="alert">
      <AlertTriangle class="h-4 w-4 shrink-0" />
      <div class="nm-dp-state-copy">
        <p class="nm-dp-state-title">脱敏明细加载失败</p>
        <p class="nm-dp-state-desc">{{ error }}</p>
      </div>
      <UiButton variant="quiet" size="sm" @click="emit('retry')">
        <RefreshCw class="h-3.5 w-3.5" />
        重试
      </UiButton>
    </div>

    <template v-else-if="details.length > 0">
      <div class="nm-dp-list-head">
        <div class="nm-dp-tabs" role="group" aria-label="按类别筛选脱敏明细">
          <button
            v-for="tab in kindTabs"
            :key="tab.key"
            type="button"
            class="nm-dp-tab"
            :class="['nm-tone--' + tab.tone, { 'is-active': activeKind === tab.key }]"
            :aria-pressed="activeKind === tab.key"
            @click="activeKind = tab.key"
          >
            <span class="nm-dp-dot"></span>
            {{ tab.label }}
            <span class="nm-dp-tab-count">{{ tab.count }}</span>
          </button>
        </div>
        <button
          v-if="canFilterUnrestored"
          type="button"
          class="nm-dp-unrestored"
          :class="{ 'is-active': onlyUnrestored }"
          :aria-pressed="onlyUnrestored"
          @click="toggleOnlyUnrestored"
        >
          仅看未还原
          <span class="nm-dp-tab-count">{{ unrestoredCount }}</span>
        </button>
      </div>

      <div class="nm-dp-table">
        <div class="nm-dp-table-head" aria-hidden="true">
          <span>假占位符</span>
          <span>类别</span>
          <span>首字符</span>
          <span>长度</span>
          <span>出现</span>
          <span>还原</span>
        </div>
        <div class="nm-dp-scroll">
          <div v-if="filteredDetails.length === 0" class="nm-dp-empty">
            当前筛选下没有明细项
          </div>
          <ul v-else class="nm-dp-rows">
            <li v-for="item in filteredDetails" :key="item.placeholder" class="nm-dp-row">
              <span class="nm-dp-ph mono" :title="item.placeholder">{{ item.placeholder }}</span>
              <div class="nm-dp-meta">
                <span class="nm-dp-kind" :class="'nm-tone--' + kindTone(item.kind)">
                  {{ kindLabel(item.kind) }}
                </span>
                <span class="nm-dp-fact" :aria-label="'首字符 ' + (item.hint || '未知')">
                  <em class="nm-dp-fact-label">首字符</em>
                  <span class="nm-dp-hint mono">{{ item.hint || "—" }}</span>
                </span>
                <span class="nm-dp-fact" :aria-label="'长度 ' + item.length + ' 字符'">
                  <em class="nm-dp-fact-label">长度</em>
                  <span>{{ item.length }} 字符</span>
                </span>
                <span class="nm-dp-fact" :aria-label="'出现 ' + item.occurrences + ' 次'">
                  <em class="nm-dp-fact-label">出现</em>
                  <span class="mono">{{ item.occurrences }} 次</span>
                </span>
                <span
                  class="nm-dp-fact nm-dp-fact--restore"
                  :class="{
                    'is-ok': item.restored > 0,
                    'is-zero': item.restored === 0 && !isPending,
                  }"
                  :aria-label="
                    isPending
                      ? '还原 待还原'
                      : item.restored > 0
                        ? '还原 ' + item.restored + ' 次'
                        : '未还原'
                  "
                >
                  <em class="nm-dp-fact-label">还原</em>
                  <template v-if="isPending">
                    <span class="nm-dp-pending">待还原</span>
                  </template>
                  <template v-else-if="item.restored > 0">
                    <CheckCircle2 class="h-3 w-3 shrink-0" />
                    <span class="mono">{{ item.restored }} 次</span>
                  </template>
                  <template v-else>
                    <span>未还原</span>
                  </template>
                </span>
              </div>
            </li>
          </ul>
        </div>
      </div>

      <p v-if="summary.truncated" class="nm-dp-trunc">
        共 {{ summary.uniqueValues }} 个唯一值，仅保留前 {{ summary.storedValues }} 条明细用于展示。
      </p>
    </template>

    <div v-else class="nm-dp-state">
      <Clock3 class="h-4 w-4 shrink-0" />
      <span>该任务尚未生成脱敏明细。</span>
    </div>
  </section>
</template>

<style scoped>
.nm-dp {
  display: grid;
  gap: 10px;
  min-width: 0;
  padding: 11px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg) 88%, var(--st-bg-soft));
}
.nm-dp-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 10px;
}
.nm-dp-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 650;
  line-height: 1.4;
}
.nm-dp-title svg {
  color: var(--st-brand);
}
.nm-dp-safe {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}

.nm-dp-verify {
  --vcolor: var(--st-brand);
  --vsoft: var(--st-brand-soft);
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: start;
  gap: 8px 9px;
  padding: 9px 10px;
  border: 1px solid color-mix(in srgb, var(--vcolor) 26%, var(--st-line));
  border-radius: 8px;
  background: color-mix(in srgb, var(--vsoft) 60%, var(--st-bg));
}
.nm-dp-verify.is-ok {
  --vcolor: var(--st-ok);
  --vsoft: var(--st-ok-soft);
}
.nm-dp-verify.is-warn {
  --vcolor: var(--st-warn);
  --vsoft: var(--st-warn-soft);
}
.nm-dp-verify.is-danger {
  --vcolor: var(--st-danger);
  --vsoft: var(--st-danger-soft);
}
.nm-dp-verify-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 7px;
  background: color-mix(in srgb, var(--vsoft) 82%, var(--st-bg));
  color: var(--vcolor);
}
.nm-dp-verify-copy {
  min-width: 0;
}
.nm-dp-verify-title {
  margin: 0;
  color: var(--vcolor);
  font-size: 11.5px;
  font-weight: 650;
  line-height: 1.45;
}
.nm-dp-verify-desc {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.5;
}
.nm-dp-verify-badge {
  flex: none;
  padding: 2px 7px;
  border: 1px solid color-mix(in srgb, var(--vcolor) 30%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--vsoft) 84%, var(--st-bg));
  color: var(--vcolor);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.45;
  white-space: nowrap;
}

.nm-dp-stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 6px;
  margin: 0;
}
.nm-dp-stat {
  min-width: 0;
  padding: 7px 8px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
}
.nm-dp-stat-label {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 10px;
  line-height: 1.35;
}
.nm-dp-stat-value {
  margin: 3px 0 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.25;
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}
.nm-dp-stat-hint {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 9.5px;
  line-height: 1.4;
}

.nm-dp-list-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.nm-dp-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  min-width: 0;
}
.nm-tone--all {
  --tcolor: var(--st-brand);
  --tsoft: var(--st-brand-soft);
}
.nm-tone--blue {
  --tcolor: var(--st-brand);
  --tsoft: var(--st-brand-soft);
}
.nm-tone--amber {
  --tcolor: var(--st-warn);
  --tsoft: var(--st-warn-soft);
}
.nm-tone--violet {
  --tcolor: var(--st-violet);
  --tsoft: var(--st-violet-soft);
}
.nm-tone--cyan {
  --tcolor: var(--st-cyan);
  --tsoft: var(--st-cyan-soft);
}
.nm-tone--rose {
  --tcolor: var(--st-danger);
  --tsoft: var(--st-danger-soft);
}
.nm-dp-tab,
.nm-dp-unrestored {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 30px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.nm-dp-tab:focus-visible,
.nm-dp-unrestored:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
@media (hover: hover) and (pointer: fine) {
  .nm-dp-tab:hover,
  .nm-dp-unrestored:hover {
    border-color: color-mix(in srgb, var(--tcolor, var(--st-brand)) 36%, var(--st-line));
    color: var(--tcolor, var(--st-ink));
  }
}
.nm-dp-tab.is-active {
  border-color: color-mix(in srgb, var(--tcolor) 40%, var(--st-line));
  background: color-mix(in srgb, var(--tsoft) 70%, var(--st-bg));
  color: var(--tcolor);
  font-weight: 600;
}
.nm-dp-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--tcolor);
  opacity: 0.82;
}
.nm-dp-tab-count {
  padding: 1px 5px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg-sink) 70%, transparent);
  color: var(--st-ink-2);
  font-size: 10px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.nm-dp-tab.is-active .nm-dp-tab-count {
  background: color-mix(in srgb, var(--tcolor) 14%, transparent);
  color: var(--tcolor);
}
.nm-dp-unrestored {
  --tcolor: var(--st-warn);
  --tsoft: var(--st-warn-soft);
  border-style: dashed;
}
.nm-dp-unrestored.is-active {
  border-style: solid;
  border-color: color-mix(in srgb, var(--st-warn) 42%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn-soft) 72%, var(--st-bg));
  color: var(--st-warn);
  font-weight: 600;
}

.nm-dp-table {
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
}
.nm-dp-table-head,
.nm-dp-row {
  display: grid;
  grid-template-columns: minmax(0, 1.7fr) 56px 52px 68px 52px 72px;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
}
.nm-dp-table-head {
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 74%, var(--st-bg));
  color: var(--st-ink-3);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.4;
}
.nm-dp-scroll {
  max-height: clamp(220px, 36vh, 400px);
  overflow-y: auto;
}
.nm-dp-rows {
  margin: 0;
  padding: 0;
  list-style: none;
}
.nm-dp-row {
  min-width: 0;
  border-top: 1px solid color-mix(in srgb, var(--st-line) 68%, transparent);
  font-size: 11px;
  line-height: 1.45;
}
.nm-dp-row:first-child {
  border-top: 0;
}
.nm-dp-row:nth-child(even) {
  background: color-mix(in srgb, var(--st-bg-soft) 30%, var(--st-bg));
}
.nm-dp-ph {
  min-width: 0;
  color: var(--st-ink);
  font-size: 10.5px;
  overflow-wrap: anywhere;
}
.nm-dp-meta {
  display: contents;
}
.nm-dp-kind {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: fit-content;
  padding: 1px 6px;
  border: 1px solid color-mix(in srgb, var(--tcolor) 28%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--tsoft) 68%, var(--st-bg));
  color: var(--tcolor);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.5;
  white-space: nowrap;
}
.nm-dp-fact {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 10.5px;
  white-space: nowrap;
}
.nm-dp-fact-label {
  display: none;
  color: var(--st-ink-3);
  font-size: 10px;
  font-style: normal;
}
.nm-dp-hint {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px;
  height: 18px;
  padding: 0 4px;
  border: 1px solid var(--st-line);
  border-radius: 4px;
  background: var(--st-bg-soft);
  color: var(--st-ink);
  font-size: 10px;
  font-weight: 600;
  line-height: 1;
}
.nm-dp-fact--restore {
  color: var(--st-ink-3);
}
.nm-dp-fact--restore.is-ok {
  color: var(--st-ok);
  font-weight: 550;
}
.nm-dp-fact--restore.is-zero {
  color: var(--st-ink-3);
}
.nm-dp-pending {
  color: var(--st-brand-text);
}
.nm-dp-empty {
  padding: 14px 10px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  text-align: center;
}
.nm-dp-trunc {
  margin: 0;
  padding: 6px 9px;
  border: 1px dashed color-mix(in srgb, var(--st-warn) 36%, var(--st-line));
  border-radius: 7px;
  background: color-mix(in srgb, var(--st-warn-soft) 46%, var(--st-bg));
  color: var(--st-ink-2);
  font-size: 10.5px;
  line-height: 1.5;
}

.nm-dp-state {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px;
  border: 1px dashed var(--st-line);
  border-radius: 8px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}
.nm-dp-state.is-error {
  border-style: solid;
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 50%, var(--st-bg));
  color: var(--st-danger);
}
.nm-dp-state-copy {
  flex: 1 1 auto;
  min-width: 0;
}
.nm-dp-state-title {
  margin: 0;
  color: var(--st-danger);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.45;
}
.nm-dp-state-desc {
  margin: 1px 0 0;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

@media (max-width: 767px) {
  .nm-dp-table-head {
    display: none;
  }
  .nm-dp-row {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 5px;
    padding: 8px 9px;
  }
  .nm-dp-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 9px;
  }
  .nm-dp-fact-label {
    display: inline;
  }
  .nm-dp-ph {
    font-size: 11px;
  }
}

@media (max-width: 639px) {
  .nm-dp {
    gap: 9px;
    padding: 10px;
  }
  .nm-dp-verify {
    grid-template-columns: auto minmax(0, 1fr);
  }
  .nm-dp-verify-badge {
    grid-column: 2;
    justify-self: start;
  }
  .nm-dp-stats {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .nm-dp-tab,
  .nm-dp-unrestored {
    min-height: 34px;
    padding: 0 10px;
  }
  .nm-dp-scroll {
    max-height: min(46vh, 380px);
  }
  .nm-dp-state {
    flex-wrap: wrap;
  }
  .nm-dp-state :deep(.st-btn) {
    min-height: 34px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .nm-dp-tab,
  .nm-dp-unrestored {
    transition: none;
  }
}
</style>
