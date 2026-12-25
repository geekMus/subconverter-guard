<script setup lang="ts">
import { t } from "@shared/i18n";
import type { TimeBucket } from "@shared/types";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, useId, watch } from "vue";

const props = defineProps<{
  data: TimeBucket[];
}>();

const hovered = ref<number | null>(null);
const chartUid = useId().replace(/[^a-zA-Z0-9_-]/g, "") || "timeline";
const wrapRef = ref<HTMLElement | null>(null);
const width = ref(760);
let resizeObserver: ResizeObserver | null = null;

const height = ref(220);
const padLeft = 36;
const padRight = 8;
const padTop = 14;
const padBottom = 26;

const innerW = computed(() => width.value - padLeft - padRight);
const innerH = computed(() => height.value - padTop - padBottom);

const scaleInfo = computed(() => {
  const rawMax = Math.max(1, ...props.data.map((b) => b.total));
  const step = Math.max(1, Math.ceil(rawMax / 4));
  const max = step * 4;
  return { max, mid: step * 2 };
});

const yTicks = computed(() => [0, scaleInfo.value.mid, scaleInfo.value.max]);

const barStep = computed(() => (props.data.length > 0 ? innerW.value / props.data.length : innerW.value));
const barWidth = computed(() => Math.max(3, Math.min(18, barStep.value * 0.56)));
const labelStep = computed(() =>
  Math.max(1, Math.ceil(props.data.length / (width.value < 480 ? 4 : 7))),
);

function measure() {
  const el = wrapRef.value;
  const nextW = el?.clientWidth ?? 760;
  const nextH = el?.clientHeight ?? 0;
  width.value = Math.max(280, Math.round(nextW));
  if (nextH >= 160) height.value = Math.round(nextH);
}

onMounted(() => {
  measure();
  if (wrapRef.value && typeof ResizeObserver !== "undefined") {
    resizeObserver = new ResizeObserver(measure);
    resizeObserver.observe(wrapRef.value);
  }
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
});

function yPos(val: number): number {
  return padTop + innerH.value - (val / scaleInfo.value.max) * innerH.value;
}

function segHeight(val: number): number {
  return (Math.max(0, val) / scaleInfo.value.max) * innerH.value;
}

function segments(bucket: TimeBucket) {
  const blocked = Math.max(0, bucket.blocked);
  const errors = Math.max(0, bucket.errors);
  const allowed = Math.max(0, bucket.total - blocked - errors);
  return { allowed, blocked, errors };
}

function barX(idx: number): number {
  return padLeft + idx * barStep.value + (barStep.value - barWidth.value) / 2;
}

function allowedY(bucket: TimeBucket): number {
  return padTop + innerH.value - segHeight(segments(bucket).allowed);
}

function blockedY(bucket: TimeBucket): number {
  return allowedY(bucket) - segHeight(segments(bucket).blocked);
}

function errorY(bucket: TimeBucket): number {
  return blockedY(bucket) - segHeight(segments(bucket).errors);
}

// 堆叠柱统一由外层 clipPath 裁切圆角，内部分段无缝拼接并略微重叠，
// 避免相邻分段各自圆角或亚像素抗锯齿在交界处露出背景缝隙。
const STACK_OVERLAP = 0.75;

function barClipId(idx: number): string {
  return `timeline-bar-${chartUid}-${idx}`;
}

function barClipUrl(idx: number): string {
  return `url(#${barClipId(idx)})`;
}

function stackHeight(bucket: TimeBucket): number {
  const seg = segments(bucket);
  return segHeight(seg.allowed) + segHeight(seg.blocked) + segHeight(seg.errors);
}

function barStackTop(bucket: TimeBucket): number {
  return padTop + innerH.value - stackHeight(bucket);
}

function allowedRenderY(bucket: TimeBucket): number {
  const seg = segments(bucket);
  const hasUpper = seg.blocked > 0 || seg.errors > 0;
  return hasUpper ? allowedY(bucket) - STACK_OVERLAP : allowedY(bucket);
}

function allowedRenderHeight(bucket: TimeBucket): number {
  const seg = segments(bucket);
  const hasUpper = seg.blocked > 0 || seg.errors > 0;
  return Math.max(2, segHeight(seg.allowed)) + (hasUpper ? STACK_OVERLAP : 0);
}

function blockedRenderY(bucket: TimeBucket): number {
  const seg = segments(bucket);
  const hasUpper = seg.errors > 0;
  return hasUpper ? blockedY(bucket) - STACK_OVERLAP : blockedY(bucket);
}

function blockedRenderHeight(bucket: TimeBucket): number {
  const seg = segments(bucket);
  const hasUpper = seg.errors > 0;
  return Math.max(2, segHeight(seg.blocked)) + (hasUpper ? STACK_OVERLAP : 0);
}

const activeBucket = computed(() =>
  hovered.value !== null ? (props.data[hovered.value] ?? null) : null,
);

const pointer = reactive({ x: 0, y: 0 });
const tooltipRef = ref<HTMLElement | null>(null);
const tooltipSize = reactive({ w: 176, h: 108 });

function trackPointer(event: MouseEvent) {
  const el = wrapRef.value;
  if (!el) return;
  const rect = el.getBoundingClientRect();
  pointer.x = event.clientX - rect.left;
  pointer.y = event.clientY - rect.top;
}

watch(activeBucket, async (bucket) => {
  if (!bucket) return;
  await nextTick();
  const el = tooltipRef.value;
  if (el) {
    tooltipSize.w = el.offsetWidth;
    tooltipSize.h = el.offsetHeight;
  }
});

const tooltipStyle = computed(() => {
  if (!activeBucket.value) return {};
  const gap = 14;
  const edge = 4;
  const maxW = Math.max(0, width.value);
  const maxH = height.value;
  let left = pointer.x + gap;
  if (left + tooltipSize.w > maxW - edge) {
    left = pointer.x - tooltipSize.w - gap;
  }
  left = Math.max(edge, Math.min(left, maxW - tooltipSize.w - edge));
  let top = pointer.y - tooltipSize.h - gap;
  if (top < edge) {
    top = pointer.y + gap;
  }
  top = Math.max(edge, Math.min(top, maxH - tooltipSize.h - edge));
  return { left: `${Math.round(left)}px`, top: `${Math.round(top)}px` };
});
</script>

<template>
  <div
    ref="wrapRef"
    class="st-timeline relative w-full"
    @mousemove="trackPointer"
    @mouseleave="hovered = null"
  >
    <svg
      v-if="data.length > 0"
      :viewBox="`0 0 ${width} ${height}`"
      :style="{ height: height + 'px' }"
      class="w-full select-none overflow-visible"
      role="img"
      :aria-label="t('请求趋势图')"
    >
      <defs>
        <clipPath
          v-for="(bucket, idx) in data"
          :id="barClipId(idx)"
          :key="'clip-' + bucket.bucketTs"
          clipPathUnits="userSpaceOnUse"
        >
          <rect
            :x="barX(idx)"
            :y="barStackTop(bucket)"
            :width="barWidth"
            :height="Math.max(0, stackHeight(bucket))"
            :rx="Math.min(4, barWidth / 2)"
          />
        </clipPath>
      </defs>

      <!-- 横向网格与 Y 轴刻度 -->
      <g v-for="(tick, i) in yTicks" :key="tick + '-' + i">
        <line
          :x1="padLeft"
          :x2="width - padRight"
          :y1="yPos(tick)"
          :y2="yPos(tick)"
          class="chart-grid"
          :class="{ 'chart-grid--base': i === 0 }"
          stroke-width="1"
        />
        <text :x="padLeft - 9" :y="yPos(tick) + 3.5" text-anchor="end" class="chart-axis">
          {{ tick }}
        </text>
      </g>

      <!-- 悬浮列高亮 -->
      <rect
        v-if="hovered !== null"
        :x="padLeft + hovered * barStep + 1"
        :y="padTop - 4"
        :width="Math.max(6, barStep - 2)"
        :height="innerH + 8"
        rx="6"
        class="chart-hover-col"
      />

      <g v-for="(bucket, idx) in data" :key="bucket.bucketTs">
        <rect
          :x="padLeft + idx * barStep"
          :y="padTop - 4"
          :width="barStep"
          :height="innerH + padBottom + 2"
          fill="transparent"
          @mouseenter="hovered = idx"
          @mouseleave="hovered = null"
        />

        <g :clip-path="barClipUrl(idx)">
          <!-- 放行（主色） -->
          <rect
            v-if="segments(bucket).allowed > 0"
            :x="barX(idx)"
            :y="allowedRenderY(bucket)"
            :width="barWidth"
            :height="allowedRenderHeight(bucket)"
            class="chart-bar chart-bar--allow"
            :class="{ 'chart-bar--active': hovered === idx }"
            @mouseenter="hovered = idx"
            @mouseleave="hovered = null"
          />

          <!-- 拦截 -->
          <rect
            v-if="segments(bucket).blocked > 0"
            :x="barX(idx)"
            :y="blockedRenderY(bucket)"
            :width="barWidth"
            :height="blockedRenderHeight(bucket)"
            class="chart-bar chart-bar--blocked"
            :class="{ 'chart-bar--active': hovered === idx }"
            @mouseenter="hovered = idx"
            @mouseleave="hovered = null"
          />

          <!-- 后端异常 -->
          <rect
            v-if="segments(bucket).errors > 0"
            :x="barX(idx)"
            :y="errorY(bucket)"
            :width="barWidth"
            :height="Math.max(2, segHeight(segments(bucket).errors))"
            class="chart-bar chart-bar--error"
            :class="{ 'chart-bar--active': hovered === idx }"
            @mouseenter="hovered = idx"
            @mouseleave="hovered = null"
          />
        </g>

        <text
          v-if="idx % labelStep === 0 || idx === data.length - 1"
          :x="padLeft + idx * barStep + barStep / 2"
          :y="height - 7"
          text-anchor="middle"
          class="chart-axis"
        >
          {{ bucket.label }}
        </text>
      </g>
    </svg>

    <div
      v-else
      class="flex min-h-[260px] items-center justify-center text-xs text-ink-3"
    >
      {{ t("暂无趋势数据") }}
    </div>

    <!-- Tooltip -->
    <div
      v-if="activeBucket"
      ref="tooltipRef"
      class="st-card pointer-events-none absolute z-10 min-w-[164px] px-3.5 py-3 text-xs shadow-st-2"
      :style="tooltipStyle"
    >
      <div class="font-mono text-[11px] font-medium text-ink">{{ activeBucket.label }}</div>
      <div class="mt-2 space-y-1.5">
        <div class="flex items-center justify-between gap-4">
          <span class="flex items-center gap-1.5 text-ink-3">
            <span class="h-2 w-2 rounded-full" style="background: var(--st-chart-1)" />
            {{ t("总计") }}
          </span>
          <strong class="mono text-ink">{{ activeBucket.total }}</strong>
        </div>
        <div class="flex items-center justify-between gap-4">
          <span class="flex items-center gap-1.5 text-ink-3">
            <span class="h-2 w-2 rounded-full" style="background: var(--st-danger)" />
            {{ t("拦截") }}
          </span>
          <strong class="mono text-ink">{{ activeBucket.blocked }}</strong>
        </div>
        <div v-if="activeBucket.errors > 0" class="flex items-center justify-between gap-4">
          <span class="flex items-center gap-1.5 text-ink-3">
            <span class="h-2 w-2 rounded-full" style="background: var(--st-warn)" />
            {{ t("异常") }}
          </span>
          <strong class="mono text-ink">{{ activeBucket.errors }}</strong>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.st-timeline {
  flex: 1 1 auto;
  min-height: 240px;
}
@media (max-width: 1023px) {
  .st-timeline {
    min-height: 260px;
  }
}
.chart-grid {
  stroke: var(--st-line);
  stroke-dasharray: 3 4;
}
.chart-grid--base {
  stroke-dasharray: none;
  stroke: var(--st-line-2);
}
.chart-axis {
  fill: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
}
.chart-hover-col {
  fill: var(--st-bg-soft);
}
.chart-bar {
  transition: opacity var(--st-t-fast) var(--st-ease);
}
.chart-bar--allow {
  fill: var(--st-chart-1);
  opacity: 0.86;
}
.chart-bar--blocked {
  fill: var(--st-danger);
  opacity: 0.9;
}
.chart-bar--error {
  fill: var(--st-warn);
  opacity: 0.85;
}
.chart-bar--active.chart-bar--allow {
  opacity: 1;
}
</style>
