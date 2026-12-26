<script setup lang="ts" generic="T">
import { t } from "@shared/i18n";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";
import type { DataTableColumn } from "./dataTable";

const props = withDefaults(
  defineProps<{
    columns: DataTableColumn<T>[];
    rows: T[];
    rowKey: (row: T, index: number) => string | number;
    label: string;
    loading?: boolean;
    skeletonRows?: number;
    empty?: boolean;
    emptyText?: string;
    clickableRows?: boolean;
    rowClass?: string | ((row: T) => string);
    rowAttrs?: (row: T) => Record<string, unknown>;
    tableClass?: string;
    maxHeight?: string | number;
    expandedRowKeys?: Array<string | number>;
    fill?: boolean;
  }>(),
  {
    loading: false,
    skeletonRows: 4,
    empty: undefined,
    emptyText: "",
    clickableRows: false,
    rowClass: "",
    rowAttrs: undefined,
    tableClass: "",
    maxHeight: undefined,
    expandedRowKeys: undefined,
    fill: false,
  },
);

const emit = defineEmits<{
  "row-click": [row: T];
}>();

const slots = defineSlots<{
  head: (slotProps: { column: DataTableColumn<T> }) => any;
  [key: `head-${string}`]: (slotProps: { column: DataTableColumn<T> }) => any;
  cell: (slotProps: { row: T; index: number; value: unknown }) => any;
  [key: `cell-${string}`]: (slotProps: { row: T; index: number; value: unknown }) => any;
  expanded: (slotProps: { row: T; index: number }) => any;
  mobile: (slotProps: { row: T; index: number }) => any;
  empty: () => any;
}>();

const viewportWidth = ref(typeof window !== "undefined" ? window.innerWidth : 1440);
const isMobileList = computed(() => viewportWidth.value <= 639 && Boolean(slots.mobile));
const emptyLabel = computed(() => props.emptyText || t("暂无数据"));
const rootRef = ref<HTMLElement | null>(null);
const fillHeight = ref(0);
const containerWidth = ref(0);
let resizeObserver: ResizeObserver | null = null;
let fillRaf: number | null = null;
const fixedLeftDivider = ref<number | null>(null);
const fixedRightDivider = ref<number | null>(null);

function onResize() {
  viewportWidth.value = window.innerWidth;
  scheduleFill();
}

function updateLayoutMetrics() {
  const root = rootRef.value;
  if (!root) return;
  const rect = root.getBoundingClientRect();
  const width = root.clientWidth;
  if (width > 0 && width !== containerWidth.value) {
    containerWidth.value = width;
    void nextTick(() => measureFixedDividerLines());
  }
  measureFixedDividerLines();
  if (!props.fill || isMobileList.value) return;
  const next = Math.round(rect.height);
  if (next > 0 && next !== fillHeight.value) fillHeight.value = next;
}

function scheduleFill() {
  if (typeof window === "undefined" || fillRaf !== null) return;
  fillRaf = window.requestAnimationFrame(() => {
    fillRaf = null;
    updateLayoutMetrics();
  });
}

function observeFill() {
  resizeObserver?.disconnect();
  resizeObserver = null;
  if (!rootRef.value || typeof ResizeObserver === "undefined") return;
  resizeObserver = new ResizeObserver(() => scheduleFill());
  resizeObserver.observe(rootRef.value);
}

onMounted(() => {
  window.addEventListener("resize", onResize, { passive: true });
  void nextTick(() => {
    observeFill();
    updateLayoutMetrics();
  });
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", onResize);
  resizeObserver?.disconnect();
  if (fillRaf !== null) window.cancelAnimationFrame(fillRaf);
});

const BREAKPOINTS: Array<[string, number]> = [
  ["sm", 640],
  ["md", 768],
  ["lg", 1024],
  ["xl", 1280],
  ["2xl", 1536],
];

function columnVisibleAt(column: DataTableColumn<T>, width: number): boolean {
  const classes = `${column.thClass ?? ""} ${column.tdClass ?? ""}`;
  if (!/(^|\s)hidden(\s|$)/.test(classes)) return true;
  for (const [prefix, minWidth] of BREAKPOINTS) {
    if (new RegExp(`(^|\\s)${prefix}:table-cell(\\s|$)`).test(classes) && width >= minWidth) {
      return true;
    }
  }
  for (const match of classes.matchAll(/(?:^|\s)min-\[(\d+)px\]:table-cell(?=\s|$)/g)) {
    if (width >= Number(match[1])) return true;
  }
  return false;
}

const visibleColumns = computed(() =>
  props.columns.filter((column) => columnVisibleAt(column, viewportWidth.value)),
);

const MIN_COLUMN_WIDTH = 48;

function numericWidth(value: unknown, fallback = 80): number {
  if (typeof value === "number" && Number.isFinite(value) && value > 0) return value;
  if (typeof value === "string") {
    const parsed = Number.parseFloat(value);
    if (Number.isFinite(parsed) && parsed > 0) return parsed;
  }
  return fallback;
}

function allocateColumnWidths(
  entries: Array<{ base: number; max: number | null; grow: number }>,
  available: number,
): number[] {
  const widths = entries.map((entry) => entry.base);
  const totalBase = widths.reduce((sum, width) => sum + width, 0);
  let remaining = available - totalBase;
  if (remaining <= 0) return widths;
  const caps = entries.map((entry) => {
    if (entry.grow <= 0) return 0;
    if (entry.max === null) return Number.POSITIVE_INFINITY;
    return Math.max(0, entry.max - entry.base);
  });
  let guard = 0;
  while (remaining > 0.5 && guard++ < 30) {
    const active: number[] = [];
    for (let index = 0; index < entries.length; index++) {
      if ((caps[index] ?? 0) > 0.5) active.push(index);
    }
    if (active.length === 0) break;
    let totalWeight = 0;
    for (const index of active) totalWeight += entries[index]!.grow;
    let used = 0;
    for (const index of active) {
      const entry = entries[index]!;
      const cap = caps[index] ?? 0;
      const share = remaining * (entry.grow / totalWeight);
      const give = Math.min(share, cap);
      widths[index] = (widths[index] ?? entry.base) + give;
      if (Number.isFinite(cap)) caps[index] = cap - give;
      used += give;
    }
    if (used <= 0.001) break;
    remaining -= used;
  }
  if (remaining > 0.5) {
    const growable: number[] = [];
    for (let index = 0; index < entries.length; index++) {
      if (entries[index]!.grow > 0) growable.push(index);
    }
    const targets = growable.length > 0 ? growable : entries.map((_, index) => index);
    let totalWeight = 0;
    if (growable.length > 0) {
      for (const index of growable) totalWeight += entries[index]!.grow;
    } else {
      totalWeight = targets.length;
    }
    if (totalWeight > 0) {
      for (const index of targets) {
        const weight = growable.length > 0 ? entries[index]!.grow : 1;
        widths[index] = (widths[index] ?? 0) + remaining * (weight / totalWeight);
      }
    }
  }
  return widths;
}

const displayColumns = computed<DataTableColumn<T>[]>(() => {
  const mapped = visibleColumns.value.map((column) => {
    let next = column;
    if (viewportWidth.value <= 639) {
      next = {
        ...column,
        width: column.mobileWidth ?? column.width,
        minWidth: column.mobileMinWidth ?? column.minWidth,
      };
    } else if (viewportWidth.value <= 1279) {
      next = {
        ...column,
        width: column.tabletWidth ?? column.width,
        minWidth: column.tabletMinWidth ?? column.minWidth,
      };
    }
    return next;
  });
  if (isMobileList.value || containerWidth.value <= 0) return mapped;
  const hasExpanded = typeof slots.expanded === "function";
  const available = containerWidth.value - (hasExpanded ? 1 : 0);
  if (available <= 64) return mapped;
  const entries = mapped.map((column) => {
    const base = Math.max(MIN_COLUMN_WIDTH, numericWidth(column.width ?? column.minWidth, MIN_COLUMN_WIDTH));
    const max = column.maxWidth !== undefined ? Math.max(base, numericWidth(column.maxWidth, base)) : null;
    return { base, max, grow: column.grow ?? 1 };
  });
  const baseTotal = entries.reduce((sum, entry) => sum + entry.base, 0);
  const resolved = allocateColumnWidths(entries, available);
  const rounded = resolved.map((width) => Math.max(MIN_COLUMN_WIDTH, Math.round(width)));
  let diff = baseTotal <= available + 0.5 ? Math.round(available) - rounded.reduce((sum, width) => sum + width, 0) : 0;
  for (let step = 0; diff !== 0 && step < entries.length * 8; step++) {
    const index = step % entries.length;
    const width = rounded[index] ?? MIN_COLUMN_WIDTH;
    if (diff > 0) {
      rounded[index] = width + 1;
      diff -= 1;
    } else if (width > MIN_COLUMN_WIDTH) {
      rounded[index] = width - 1;
      diff += 1;
    }
  }
  return mapped.map((column, index) => ({
    ...column,
    width: rounded[index] ?? numericWidth(column.width ?? column.minWidth),
    minWidth: undefined,
  }));
});

function measureFixedDividerLines() {
  const root = rootRef.value;
  if (!root || isMobileList.value || props.rows.length === 0 || !root.querySelector(".el-table")) {
    fixedLeftDivider.value = null;
    fixedRightDivider.value = null;
    return;
  }
  const rootRect = root.getBoundingClientRect();
  const originLeft = rootRect.left + root.clientLeft;
  const dpr = window.devicePixelRatio || 1;
  const snapViewportX = (viewportX: number) => Math.round(viewportX * dpr) / dpr;
  const positionOf = (viewportX: number): number | null => {
    const relative = snapViewportX(viewportX) - originLeft;
    if (!Number.isFinite(relative) || relative <= 0 || relative >= root.clientWidth) return null;
    return Math.round(relative * 100) / 100;
  };
  const leftCell = root.querySelector<HTMLElement>(
    ".el-table__header th.el-table__cell.el-table-fixed-column--left.is-last-column",
  );
  const rightCell = root.querySelector<HTMLElement>(
    ".el-table__header th.el-table__cell.el-table-fixed-column--right.is-first-column",
  );
  fixedLeftDivider.value = leftCell ? positionOf(leftCell.getBoundingClientRect().right - 1) : null;
  fixedRightDivider.value = rightCell ? positionOf(rightCell.getBoundingClientRect().left) : null;
}

function rowKeyOf(row: T): string {
  const raw = typeof row === "object" && row !== null ? toRaw(row) : null;
  let index = props.rows.indexOf(row);
  if (index < 0 && raw) {
    index = props.rows.findIndex((item) => toRaw(item) === raw);
  }
  return String(props.rowKey(row, index >= 0 ? index : 0));
}

const showSkeleton = computed(() => props.loading && props.rows.length === 0);
const tableHeight = computed<number | undefined>(() =>
  props.fill && !isMobileList.value && fillHeight.value > 0 ? fillHeight.value : undefined,
);
const expandedKeys = computed<string[]>(() =>
  (props.expandedRowKeys ?? []).map((key) => String(key)),
);

const tableRef = ref<{
  toggleRowExpansion: (row: T, expanded?: boolean) => void;
  doLayout?: () => void;
} | null>(null);

async function syncExpandedRows() {
  await nextTick();
  const table = tableRef.value;
  if (!table || !slots.expanded) return;
  const keys = new Set(expandedKeys.value);
  for (const row of props.rows) {
    table.toggleRowExpansion(row, keys.has(rowKeyOf(row)));
  }
}

watch(
  [() => props.expandedRowKeys, () => props.rows, () => Boolean(slots.expanded)],
  () => {
    void syncExpandedRows();
  },
  { immediate: true, deep: true, flush: "post" },
);

watch(
  [() => props.rows, () => props.rows.length, () => props.columns, viewportWidth, () => props.fill, showSkeleton],
  async () => {
    await nextTick();
    tableRef.value?.doLayout?.();
    measureFixedDividerLines();
    observeFill();
    scheduleFill();
  },
  { flush: "post" },
);

watch(isMobileList, async () => {
  await nextTick();
  observeFill();
  scheduleFill();
});

function alignValue(align?: string): "left" | "center" | "right" {
  if (align === "right") return "right";
  if (align === "center") return "center";
  return "left";
}

function rowClassFor({ row }: { row: T }): string {
  if (typeof props.rowClass === "function") return props.rowClass(row);
  return props.rowClass || "";
}

function cellValue(row: T, column: DataTableColumn<T>): unknown {
  if (column.format) return column.format(row);
  return (row as Record<string, unknown>)[column.key] ?? "";
}

function onRowClick(row: T) {
  if (props.clickableRows) emit("row-click", row);
}
</script>

<template>
  <div
    ref="rootRef"
    class="st-data-table"
    :class="{
      'st-data-table--clickable': clickableRows,
      'st-data-table--expanded': Boolean(slots.expanded),
      'st-data-table--mobile': isMobileList,
      'st-data-table--fill': fill && !isMobileList,
    }"
    role="region"
    :aria-label="label"
  >
    <div v-if="isMobileList" class="st-mobile-list">
      <template v-if="showSkeleton">
        <div v-for="n in skeletonRows" :key="'mobile-skeleton-' + n" class="st-mobile-list-skeleton" aria-hidden="true">
          <span class="st-skeleton h-3.5 w-1/3"></span>
          <span class="st-skeleton h-3 w-2/3"></span>
          <span class="st-skeleton h-2.5 w-1/2"></span>
        </div>
      </template>
      <div v-else-if="rows.length === 0" class="st-mobile-list-empty">
        <slot name="empty">{{ emptyLabel }}</slot>
      </div>
      <ul v-else class="st-mobile-list-items">
        <li v-for="(row, index) in rows" :key="rowKeyOf(row)" class="st-mobile-list-item">
          <slot name="mobile" :row="row" :index="index" />
        </li>
      </ul>
    </div>
    <el-table
      v-else
      ref="tableRef"
      v-loading="showSkeleton"
      :data="rows"
      :row-key="rowKeyOf"
      :height="tableHeight"
      :max-height="maxHeight"
      border
      scrollbar-always-on
      :empty-text="emptyLabel"
      :row-class-name="rowClassFor"
      :class="['st-data-table__table', tableClass]"
      @row-click="onRowClick"
    >
      <el-table-column
        v-if="slots.expanded"
        type="expand"
        width="1"
        :resizable="false"
        class-name="st-data-table__expand-col"
      >
        <template #default="scope">
          <template v-if="scope.$index >= 0">
            <slot name="expanded" :row="scope.row" :index="scope.$index" />
          </template>
        </template>
      </el-table-column>
      <el-table-column
        v-for="column in displayColumns"
        :key="column.key"
        :prop="column.key"
        :label="column.label"
        :align="alignValue(column.align)"
        :header-align="alignValue(column.align)"
        :fixed="column.fixed"
        :resizable="false"
        :width="column.width"
        :min-width="column.minWidth"
        :class-name="column.tdClass"
        :label-class-name="column.thClass"
      >
        <template #header="scope">
          <slot
            v-if="slots[`head-${column.key}`]"
            :name="`head-${column.key}`"
            v-bind="scope"
            :column="column"
          />
          <template v-else>{{ column.label }}</template>
        </template>
        <template #default="scope">
          <template v-if="scope.$index >= 0">
            <slot
              v-if="slots[`cell-${column.key}`]"
              :name="`cell-${column.key}`"
              :row="scope.row"
              :index="scope.$index"
              :value="cellValue(scope.row, column)"
            />
            <template v-else>{{ cellValue(scope.row, column) }}</template>
          </template>
        </template>
      </el-table-column>
      <template #empty>
        <slot name="empty">{{ emptyLabel }}</slot>
      </template>
    </el-table>
    <div
      v-if="!isMobileList && rows.length > 0 && fixedLeftDivider !== null"
      class="st-data-table__fixed-divider"
      :style="{ left: `${fixedLeftDivider}px` }"
      aria-hidden="true"
    />
    <div
      v-if="!isMobileList && rows.length > 0 && fixedRightDivider !== null"
      class="st-data-table__fixed-divider"
      :style="{ left: `${fixedRightDivider}px` }"
      aria-hidden="true"
    />
  </div>
</template>

<style scoped>
.st-data-table {
  position: relative;
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
.st-data-table__fixed-divider {
  position: absolute;
  top: 0;
  bottom: 0;
  z-index: 4;
  width: 1px;
  background: var(--st-line);
  pointer-events: none;
}
.st-data-table--fill {
  flex: 1 1 0;
}
.st-data-table__table {
  flex: 1 1 auto;
  width: 100%;
  min-height: 0;
}
</style>
