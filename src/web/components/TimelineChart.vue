<script setup lang="ts">
import type { TimeBucket } from "@shared/types";
import { computed, ref } from "vue";

const props = defineProps<{
  data: TimeBucket[];
}>();

const hovered = ref<number | null>(null);

const width = 760;
const height = 210;
const padLeft = 36;
const padRight = 12;
const padTop = 16;
const padBottom = 28;

const innerW = width - padLeft - padRight;
const innerH = height - padTop - padBottom;

const maxValue = computed(() => {
  const max = Math.max(1, ...props.data.map((b) => b.total));
  return Math.ceil(max / 4) * 4;
});

const yTicks = computed(() => {
  const m = maxValue.value;
  return [0, Math.round(m / 2), m];
});

const barStep = computed(() => (props.data.length > 0 ? innerW / props.data.length : innerW));
const barWidth = computed(() => Math.max(4, barStep.value * 0.62));

const labelStep = computed(() => Math.max(1, Math.ceil(props.data.length / 8)));

function yPos(val: number): number {
  return padTop + innerH - (val / maxValue.value) * innerH;
}

const activeBucket = computed(() => (hovered.value !== null ? props.data[hovered.value] ?? null : null));
</script>

<template>
  <div class="relative w-full">
    <svg
      :viewBox="`0 0 ${width} ${height}`"
      class="h-[210px] w-full overflow-visible select-none"
      role="img"
      aria-label="请求趋势图"
    >
      <!-- Horizontal grid -->
      <g v-for="tick in yTicks" :key="tick">
        <line
          :x1="padLeft"
          :x2="width - padRight"
          :y1="yPos(tick)"
          :y2="yPos(tick)"
          class="stroke-slate-200 dark:stroke-slate-800"
          stroke-dasharray="3 3"
          stroke-width="1"
        />
        <text
          :x="padLeft - 8"
          :y="yPos(tick) + 4"
          text-anchor="end"
          class="fill-slate-400 text-[10px]"
        >
          {{ tick }}
        </text>
      </g>

      <!-- Bars -->
      <g v-for="(bucket, idx) in data" :key="bucket.bucketTs">
        <rect
          :x="padLeft + idx * barStep"
          :y="padTop"
          :width="barStep"
          :height="innerH"
          fill="transparent"
          @mouseenter="hovered = idx"
          @mouseleave="hovered = null"
        />
        <!-- Allowed base -->
        <rect
          :x="padLeft + idx * barStep + (barStep - barWidth) / 2"
          :y="yPos(bucket.total)"
          :width="barWidth"
          :height="Math.max(0, innerH - (yPos(bucket.total) - padTop))"
          rx="3"
          class="transition-opacity"
          :class="hovered === idx ? 'fill-sky-400' : 'fill-sky-500/80 dark:fill-sky-500/70'"
          @mouseenter="hovered = idx"
          @mouseleave="hovered = null"
        />
        <!-- Blocked overlay -->
        <rect
          v-if="bucket.blocked > 0"
          :x="padLeft + idx * barStep + (barStep - barWidth) / 2"
          :y="yPos(bucket.blocked)"
          :width="barWidth"
          :height="Math.max(2, innerH - (yPos(bucket.blocked) - padTop))"
          rx="2"
          class="fill-rose-500/90"
          @mouseenter="hovered = idx"
          @mouseleave="hovered = null"
        />
        <!-- X label -->
        <text
          v-if="idx % labelStep === 0 || idx === data.length - 1"
          :x="padLeft + idx * barStep + barStep / 2"
          :y="height - 8"
          text-anchor="middle"
          class="fill-slate-400 text-[10px]"
        >
          {{ bucket.label }}
        </text>
      </g>
    </svg>

    <!-- Tooltip -->
    <div
      v-if="activeBucket"
      class="panel pointer-events-none absolute top-1 right-2 rounded-lg px-3 py-2 text-xs shadow-lg"
    >
      <div class="mono text-main font-medium">{{ activeBucket.label }}</div>
      <div class="mt-1 flex items-center gap-3">
        <span class="flex items-center gap-1.5 text-sub">
          <span class="h-2 w-2 rounded-full bg-sky-500" />
          总计 <strong class="mono text-main">{{ activeBucket.total }}</strong>
        </span>
        <span class="flex items-center gap-1.5 text-sub">
          <span class="h-2 w-2 rounded-full bg-rose-500" />
          拦截 <strong class="mono text-main">{{ activeBucket.blocked }}</strong>
        </span>
        <span v-if="activeBucket.errors > 0" class="flex items-center gap-1.5 text-sub">
          <span class="h-2 w-2 rounded-full bg-amber-500" />
          异常 <strong class="mono text-main">{{ activeBucket.errors }}</strong>
        </span>
      </div>
    </div>
  </div>
</template>
