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
const KNOWN_KINDS = new Set<string>(KIND_ORDER);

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
    if (KNOWN_KINDS.has(kind) || count <= 0) continue;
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

const groupedDetails = computed(() => {
  const buckets = new Map<string, NodeMaskTaskDetail[]>();
  for (const item of filteredDetails.value) {
    const key = KNOWN_KINDS.has(item.kind) ? item.kind : "other";
    const bucket = buckets.get(key);
    if (bucket) bucket.push(item);
    else buckets.set(key, [item]);
  }
  const order: string[] = [...KIND_ORDER, "other"];
  return order
    .filter((key) => buckets.has(key))
    .map((key) => ({
      key,
      label: key === "other" ? "其他" : kindLabel(key),
      tone: key === "other" ? "blue" : kindTone(key),
      items: buckets.get(key) ?? [],
    }));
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
    desc: "后端响应未通过还原校验或未执行还原，请结合处理阶段排查。",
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

function restoreTone(item: NodeMaskTaskDetail): string {
  if (isPending.value) return "is-pending";
  return item.restored > 0 ? "is-ok" : "is-warn";
}

function restoreLabel(item: NodeMaskTaskDetail): string {
  if (isPending.value) return "待还原";
  return item.restored > 0 ? "还原 ×" + String(item.restored) : "未还原";
}

function maskedValue(item: NodeMaskTaskDetail): string {
  const hint = (item.hint || "").slice(0, 1);
  const total = Math.max(1, Number(item.length) || 1);
  const prefix = item.kind === "path" ? "/" : "";
  const bodyLength = Math.max(0, total - prefix.length);
  const shown = Math.min(bodyLength, 64);
  const hintPart = hint.slice(0, shown);
  const dots = Math.max(0, shown - hintPart.length);
  const overflow = bodyLength > shown ? "…" : "";
  return prefix + hintPart + "•".repeat(dots) + overflow;
}
</script>

<template>
  <section class="nm-diff" aria-label="脱敏明细与还原校验">
    <div class="nm-diff-verify" :class="'is-' + verify.tone" role="status">
      <span class="nm-diff-verify-icon">
        <component :is="verify.icon" class="h-4 w-4" />
      </span>
      <div class="nm-diff-verify-copy">
        <p class="nm-diff-verify-title">{{ verify.title }}</p>
        <p class="nm-diff-verify-desc">{{ verify.desc }}</p>
      </div>
      <span class="nm-diff-verify-badge">{{ verify.badge }}</span>
    </div>

    <dl class="nm-diff-stats">
      <div v-for="item in statItems" :key="item.label" class="nm-diff-stat">
        <dt class="nm-diff-stat-label">{{ item.label }}</dt>
        <dd class="nm-diff-stat-value mono">{{ item.value }}</dd>
        <dd class="nm-diff-stat-hint">{{ item.hint }}</dd>
      </div>
    </dl>

    <div v-if="loading" class="nm-diff-state">
      <span class="st-spinner"></span>
      <span>正在读取脱敏明细…</span>
    </div>

    <div v-else-if="error" class="nm-diff-state is-error" role="alert">
      <AlertTriangle class="h-4 w-4 shrink-0" />
      <div class="nm-diff-state-copy">
        <p class="nm-diff-state-title">脱敏明细加载失败</p>
        <p class="nm-diff-state-desc">{{ error }}</p>
      </div>
      <UiButton variant="quiet" size="sm" @click="emit('retry')">
        <RefreshCw class="h-3.5 w-3.5" />
        重试
      </UiButton>
    </div>

    <template v-else-if="details.length > 0">
      <div class="nm-diff-toolbar">
        <div class="nm-diff-toolbar-main">
          <div class="nm-diff-tabs" role="group" aria-label="按类别筛选脱敏明细">
            <button
              v-for="tab in kindTabs"
              :key="tab.key"
              type="button"
              class="nm-diff-tab"
              :class="['nm-tone--' + tab.tone, { 'is-active': activeKind === tab.key }]"
              :aria-pressed="activeKind === tab.key"
              @click="activeKind = tab.key"
            >
              <span class="nm-diff-dot"></span>
              {{ tab.label }}
              <span class="nm-diff-tab-count">{{ tab.count }}</span>
            </button>
          </div>
          <button
            v-if="canFilterUnrestored"
            type="button"
            class="nm-diff-unrestored"
            :class="{ 'is-active': onlyUnrestored }"
            :aria-pressed="onlyUnrestored"
            @click="toggleOnlyUnrestored"
          >
            仅看未还原
            <span class="nm-diff-tab-count">{{ unrestoredCount }}</span>
          </button>
        </div>
        <div class="nm-diff-legend" aria-hidden="true">
          <span class="nm-diff-legend-item is-del"><b>-</b> 后端看到</span>
          <span class="nm-diff-legend-item is-add"><b>+</b> 还原后（已隐去）</span>
        </div>
      </div>

      <div class="nm-diff-viewer" role="region" aria-label="脱敏对比明细" tabindex="0">
        <section v-for="group in groupedDetails" :key="group.key" class="nm-diff-group">
          <header class="nm-diff-hunk">
            <span class="nm-diff-hunk-mark" aria-hidden="true">@@</span>
            <span class="nm-diff-hunk-kind" :class="'nm-tone--' + group.tone">
              {{ group.label }}
            </span>
            <span class="nm-diff-hunk-count">{{ group.items.length }} 项</span>
          </header>
          <div v-for="item in group.items" :key="group.key + ':' + item.placeholder" class="nm-diff-entry">
            <div class="nm-diff-row nm-diff-row--del">
              <span class="nm-diff-gutter" aria-hidden="true">-</span>
              <code class="nm-diff-code">{{ item.placeholder }}</code>
              <span class="nm-diff-row-meta">
                <span class="nm-diff-row-tag">假值</span>
              </span>
            </div>
            <div class="nm-diff-row nm-diff-row--add" :class="restoreTone(item)">
              <span class="nm-diff-gutter" aria-hidden="true">+</span>
              <code class="nm-diff-code">{{ maskedValue(item) }}</code>
              <span class="nm-diff-row-meta">
                <span class="nm-diff-meta-text">
                  首字符 {{ item.hint || "—" }} · {{ item.length }} 位 · 出现 ×{{ item.occurrences }}
                </span>
                <span class="nm-diff-restore" :class="restoreTone(item)">
                  {{ restoreLabel(item) }}
                </span>
              </span>
            </div>
          </div>
        </section>
        <p v-if="groupedDetails.length === 0" class="nm-diff-empty">当前筛选下没有明细项</p>
      </div>

      <p v-if="summary.truncated" class="nm-diff-trunc">
        共 {{ summary.uniqueValues }} 个唯一值，仅保留前 {{ summary.storedValues }} 条明细用于展示。
      </p>
    </template>

    <div v-else class="nm-diff-state">
      <Clock3 class="h-4 w-4 shrink-0" />
      <span>该任务尚未生成脱敏明细。</span>
    </div>
  </section>
</template>

<style scoped>
.nm-diff {
  display: grid;
  gap: 12px;
  min-width: 0;
}

.nm-diff-verify {
  --vcolor: var(--st-brand);
  --vsoft: var(--st-brand-soft);
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: start;
  gap: 8px 10px;
  padding: 10px 12px;
  border: 1px solid color-mix(in srgb, var(--vcolor) 26%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--vsoft) 58%, var(--st-bg));
}
.nm-diff-verify.is-ok {
  --vcolor: var(--st-ok);
  --vsoft: var(--st-ok-soft);
}
.nm-diff-verify.is-warn {
  --vcolor: var(--st-warn);
  --vsoft: var(--st-warn-soft);
}
.nm-diff-verify.is-danger {
  --vcolor: var(--st-danger);
  --vsoft: var(--st-danger-soft);
}
.nm-diff-verify-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--vsoft) 82%, var(--st-bg));
  color: var(--vcolor);
}
.nm-diff-verify-copy {
  min-width: 0;
}
.nm-diff-verify-title {
  margin: 0;
  color: var(--vcolor);
  font-size: 12px;
  font-weight: 650;
  line-height: 1.45;
}
.nm-diff-verify-desc {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.55;
}
.nm-diff-verify-badge {
  flex: none;
  padding: 2px 8px;
  border: 1px solid color-mix(in srgb, var(--vcolor) 30%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--vsoft) 84%, var(--st-bg));
  color: var(--vcolor);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.45;
  white-space: nowrap;
}

.nm-diff-stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  margin: 0;
}
.nm-diff-stat {
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.nm-diff-stat-label {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.35;
}
.nm-diff-stat-value {
  margin: 3px 0 0;
  color: var(--st-ink);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.25;
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}
.nm-diff-stat-hint {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 10px;
  line-height: 1.4;
}

.nm-diff-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
}
.nm-diff-toolbar-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.nm-diff-tabs {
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
.nm-diff-tab,
.nm-diff-unrestored {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 30px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11.5px;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.nm-diff-tab:focus-visible,
.nm-diff-unrestored:focus-visible,
.nm-diff-viewer:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
@media (hover: hover) and (pointer: fine) {
  .nm-diff-tab:hover,
  .nm-diff-unrestored:hover {
    border-color: color-mix(in srgb, var(--tcolor, var(--st-brand)) 36%, var(--st-line));
    color: var(--tcolor, var(--st-ink));
  }
}
.nm-diff-tab.is-active {
  border-color: color-mix(in srgb, var(--tcolor) 40%, var(--st-line));
  background: color-mix(in srgb, var(--tsoft) 70%, var(--st-bg));
  color: var(--tcolor);
  font-weight: 600;
}
.nm-diff-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--tcolor);
  opacity: 0.82;
}
.nm-diff-tab-count {
  padding: 1px 5px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg-sink) 70%, transparent);
  color: var(--st-ink-2);
  font-size: 10px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.nm-diff-tab.is-active .nm-diff-tab-count {
  background: color-mix(in srgb, var(--tcolor) 14%, transparent);
  color: var(--tcolor);
}
.nm-diff-unrestored {
  --tcolor: var(--st-warn);
  --tsoft: var(--st-warn-soft);
  border-style: dashed;
}
.nm-diff-unrestored.is-active {
  border-style: solid;
  border-color: color-mix(in srgb, var(--st-warn) 42%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn-soft) 72%, var(--st-bg));
  color: var(--st-warn);
  font-weight: 600;
}
.nm-diff-legend {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}
.nm-diff-legend-item {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  white-space: nowrap;
}
.nm-diff-legend-item b {
  display: inline-grid;
  place-items: center;
  width: 15px;
  height: 15px;
  border-radius: 4px;
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 700;
  line-height: 1;
}
.nm-diff-legend-item.is-del b {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.nm-diff-legend-item.is-add b {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.nm-diff-viewer {
  max-height: clamp(240px, 46vh, 540px);
  overflow-y: auto;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.55;
}
.nm-diff-group + .nm-diff-group .nm-diff-hunk {
  border-top: 1px solid var(--st-line);
}
.nm-diff-hunk {
  position: sticky;
  top: 0;
  z-index: 1;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  padding: 6px 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 92%, var(--st-brand) 8%);
  color: var(--st-ink-2);
  font-size: 10.5px;
  line-height: 1.45;
}
.nm-diff-hunk-mark {
  color: var(--st-ink-3);
  font-weight: 700;
  letter-spacing: 0.04em;
}
.nm-diff-hunk-kind {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  border: 1px solid color-mix(in srgb, var(--tcolor) 28%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--tsoft) 68%, var(--st-bg));
  color: var(--tcolor);
  font-family: var(--st-font-sans, inherit);
  font-size: 10.5px;
  font-weight: 650;
  line-height: 1.5;
}
.nm-diff-hunk-count {
  color: var(--st-ink-3);
}
.nm-diff-entry {
  border-top: 1px solid color-mix(in srgb, var(--st-line) 55%, transparent);
}
.nm-diff-group .nm-diff-entry:first-of-type {
  border-top: 0;
}
.nm-diff-row {
  display: grid;
  grid-template-columns: 22px minmax(120px, 1.05fr) minmax(0, 1fr);
  align-items: start;
  gap: 8px;
  min-width: 0;
  padding: 5px 10px 5px 4px;
}
.nm-diff-row--del {
  background: color-mix(in srgb, var(--st-danger-soft) 56%, var(--st-bg));
}
.nm-diff-row--del + .nm-diff-row--add {
  border-top: 1px solid color-mix(in srgb, var(--st-line) 32%, transparent);
}
.nm-diff-row--add {
  background: color-mix(in srgb, var(--st-ok-soft) 52%, var(--st-bg));
}
.nm-diff-gutter {
  display: inline-grid;
  place-items: center;
  width: 22px;
  height: 22px;
  padding-top: 1px;
  font-family: var(--st-font-mono);
  font-size: 13px;
  font-weight: 700;
  line-height: 1;
  user-select: none;
}
.nm-diff-row--del .nm-diff-gutter {
  color: var(--st-danger);
}
.nm-diff-row--add .nm-diff-gutter {
  color: var(--st-ok);
}
.nm-diff-row--add.is-pending .nm-diff-gutter {
  color: var(--st-brand-text, var(--st-brand));
}
.nm-diff-code {
  min-width: 0;
  padding-top: 1px;
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.nm-diff-row--del .nm-diff-code {
  color: color-mix(in srgb, var(--st-ink) 86%, var(--st-danger));
}
.nm-diff-row--add .nm-diff-code {
  color: color-mix(in srgb, var(--st-ink) 88%, var(--st-ok));
}
.nm-diff-row-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 4px 8px;
  min-width: 0;
  padding-top: 1px;
  font-family: var(--st-font-sans, inherit);
  font-size: 10.5px;
  line-height: 1.5;
}
.nm-diff-row-tag {
  padding: 1px 6px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 26%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-danger-soft) 76%, var(--st-bg));
  color: var(--st-danger);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.45;
  white-space: nowrap;
}
.nm-diff-meta-text {
  color: var(--st-ink-3);
  overflow-wrap: anywhere;
}
.nm-diff-restore {
  flex: none;
  padding: 1px 7px;
  border: 1px solid color-mix(in srgb, var(--rcolor, var(--st-ink-3)) 28%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--rsoft, var(--st-bg-soft)) 78%, var(--st-bg));
  color: var(--rcolor, var(--st-ink-2));
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.45;
  white-space: nowrap;
}
.nm-diff-restore.is-ok {
  --rcolor: var(--st-ok);
  --rsoft: var(--st-ok-soft);
}
.nm-diff-restore.is-warn {
  --rcolor: var(--st-warn);
  --rsoft: var(--st-warn-soft);
}
.nm-diff-restore.is-pending {
  --rcolor: var(--st-brand-text, var(--st-brand));
  --rsoft: var(--st-brand-soft);
}
.nm-diff-empty {
  padding: 18px 12px;
  color: var(--st-ink-3);
  font-family: var(--st-font-sans, inherit);
  font-size: 12px;
  text-align: center;
}
.nm-diff-trunc {
  margin: 0;
  padding: 7px 10px;
  border: 1px dashed color-mix(in srgb, var(--st-warn) 36%, var(--st-line));
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-warn-soft) 46%, var(--st-bg));
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.5;
}

.nm-diff-state {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 11px;
  border: 1px dashed var(--st-line);
  border-radius: 9px;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
}
.nm-diff-state.is-error {
  border-style: solid;
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 50%, var(--st-bg));
  color: var(--st-danger);
}
.nm-diff-state-copy {
  flex: 1 1 auto;
  min-width: 0;
}
.nm-diff-state-title {
  margin: 0;
  color: var(--st-danger);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
}
.nm-diff-state-desc {
  margin: 1px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

@media (max-width: 767px) {
  .nm-diff-row {
    grid-template-columns: 20px minmax(0, 1fr);
    gap: 2px 6px;
    padding: 6px 9px 6px 4px;
  }
  .nm-diff-row-meta {
    grid-column: 2;
    justify-content: flex-start;
    padding-top: 0;
  }
  .nm-diff-gutter {
    width: 20px;
  }
  .nm-diff-legend {
    width: 100%;
  }
}

@media (max-width: 639px) {
  .nm-diff {
    gap: 10px;
  }
  .nm-diff-verify {
    grid-template-columns: auto minmax(0, 1fr);
    padding: 9px 10px;
  }
  .nm-diff-verify-badge {
    grid-column: 2;
    justify-self: start;
  }
  .nm-diff-stats {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px;
  }
  .nm-diff-tab,
  .nm-diff-unrestored {
    min-height: 34px;
    padding: 0 10px;
  }
  .nm-diff-viewer {
    max-height: min(46vh, 420px);
  }
  .nm-diff-state {
    flex-wrap: wrap;
  }
  .nm-diff-state :deep(.st-btn) {
    min-height: 34px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .nm-diff-tab,
  .nm-diff-unrestored {
    transition: none;
  }
}
</style>
