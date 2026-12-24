<script setup lang="ts" generic="T">
import { t } from "@shared/i18n";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";
import { registerColumnResize, unregisterColumnResize } from "../../tableColumnResize";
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
    columnResizeKey?: string;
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
    columnResizeKey: "",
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

function onResize() {
  viewportWidth.value = window.innerWidth;
  scheduleFill();
}

function updateLayoutMetrics() {
  const root = rootRef.value;
  if (!root) return;
  const rect = root.getBoundingClientRect();
  const width = root.clientWidth;
  if (width > 0 && width !== containerWidth.value) containerWidth.value = width;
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

type ColumnResizeMode = "desktop" | "tablet";

const MIN_COLUMN_WIDTH = 80;
const resizeMode = computed<ColumnResizeMode>(() => (viewportWidth.value <= 1279 ? "tablet" : "desktop"));
const columnWidths = ref<Record<string, number>>({});
const hasStoredColumnWidths = ref(false);

function columnWidthStorageKey(mode: ColumnResizeMode = resizeMode.value): string {
  return `sg_table_col_widths:${props.columnResizeKey}:${mode}`;
}

function readColumnWidths(mode: ColumnResizeMode): Record<string, number> {
  if (typeof window === "undefined" || !props.columnResizeKey) return {};
  try {
    const raw = window.localStorage.getItem(columnWidthStorageKey(mode));
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    const next: Record<string, number> = {};
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
        if (typeof value === "number" && Number.isFinite(value) && value > 0) {
          next[key] = Math.max(MIN_COLUMN_WIDTH, Math.round(value));
        }
      }
    }
    return next;
  } catch {
    return {};
  }
}

function loadColumnWidths() {
  if (typeof window === "undefined" || !props.columnResizeKey) {
    columnWidths.value = {};
    hasStoredColumnWidths.value = false;
    return;
  }
  const desktop = readColumnWidths("desktop");
  const tablet = readColumnWidths("tablet");
  columnWidths.value = resizeMode.value === "desktop" ? desktop : tablet;
  hasStoredColumnWidths.value = Object.keys(desktop).length > 0 || Object.keys(tablet).length > 0;
}

function persistColumnWidths(next: Record<string, number>) {
  if (typeof window === "undefined" || !props.columnResizeKey) return;
  try {
    window.localStorage.setItem(columnWidthStorageKey(), JSON.stringify(next));
  } catch {
    // localStorage 不可用时仅本次生效
  }
}

const COLUMN_RESIZE_HIT_LEFT = 6;
const COLUMN_RESIZE_HIT_RIGHT = 4;

interface ColumnResizeSession {
  key: string;
  startX: number;
  startWidth: number;
  restoreWidths: Record<string, number>;
  frozenWidths: Record<string, number>;
  lastWidth: number;
  moved: boolean;
  headerCell: HTMLElement;
}

let resizeState: ColumnResizeSession | null = null;

function headerColumnAt(th: HTMLElement): { column: DataTableColumn<T>; index: number } | null {
  const row = th.parentElement;
  if (!row) return null;
  const cells = Array.from(row.children).filter(
    (el) => el.classList.contains("el-table__cell") && !el.classList.contains("st-data-table__filler-col"),
  ) as HTMLElement[];
  const visualIndex = cells.indexOf(th);
  if (visualIndex < 0) return null;
  const expandOffset = cells.some((cell) => cell.classList.contains("st-data-table__expand-col")) ? 1 : 0;
  const index = visualIndex - expandOffset;
  const column = displayColumns.value[index];
  if (!column || !isColumnResizable(column, index)) return null;
  return { column, index };
}

function onColumnResizeMove(event: PointerEvent) {
  if (!resizeState) return;
  const delta = event.clientX - resizeState.startX;
  const width = Math.max(MIN_COLUMN_WIDTH, Math.round(resizeState.startWidth + delta));
  if (width === resizeState.lastWidth) return;
  resizeState.moved = true;
  resizeState.lastWidth = width;
  columnWidths.value = { ...resizeState.frozenWidths, [resizeState.key]: width };
}

function onColumnResizeKeyDown(event: KeyboardEvent) {
  if (event.key === "Escape") stopColumnResize(false);
}

function onColumnResizeUp() {
  stopColumnResize(true);
}

function onColumnResizeCancel() {
  stopColumnResize(false);
}

function stopColumnResize(persist: boolean) {
  const state = resizeState;
  if (!state) return;
  resizeState = null;
  state.headerCell.classList.remove("st-data-table__resizing-column");
  document.body.classList.remove("st-col-resizing");
  window.removeEventListener("pointermove", onColumnResizeMove);
  window.removeEventListener("pointerup", onColumnResizeUp);
  window.removeEventListener("pointercancel", onColumnResizeCancel);
  window.removeEventListener("blur", onColumnResizeCancel);
  window.removeEventListener("keydown", onColumnResizeKeyDown);
  if (!state.moved) return;
  const startRounded = Math.max(MIN_COLUMN_WIDTH, Math.round(state.startWidth));
  if (!persist || state.lastWidth === startRounded) {
    columnWidths.value = state.restoreWidths;
    return;
  }
  const next = { ...state.frozenWidths, [state.key]: state.lastWidth };
  columnWidths.value = next;
  hasStoredColumnWidths.value = true;
  persistColumnWidths(next);
  void nextTick(() => tableRef.value?.doLayout?.());
}

function snapshotColumnWidths(): Record<string, number> {
  const snapshot: Record<string, number> = {};
  for (const column of displayColumns.value) {
    snapshot[column.key] = Math.max(
      MIN_COLUMN_WIDTH,
      Math.round(numericWidth(column.width ?? column.minWidth, MIN_COLUMN_WIDTH)),
    );
  }
  return snapshot;
}

function startColumnResize(event: PointerEvent, column: DataTableColumn<T>, headerCell: HTMLElement, startWidth: number) {
  const restoreWidths = { ...columnWidths.value };
  const frozenWidths = { ...restoreWidths, ...snapshotColumnWidths() };
  const startRounded = Math.max(MIN_COLUMN_WIDTH, Math.round(startWidth));
  frozenWidths[column.key] = startRounded;
  resizeState = {
    key: column.key,
    startX: event.clientX,
    startWidth,
    restoreWidths,
    frozenWidths,
    lastWidth: startRounded,
    moved: false,
    headerCell,
  };
  headerCell.classList.add("st-data-table__resizing-column");
  document.body.classList.add("st-col-resizing");
  window.addEventListener("pointermove", onColumnResizeMove);
  window.addEventListener("pointerup", onColumnResizeUp);
  window.addEventListener("pointercancel", onColumnResizeCancel);
  window.addEventListener("blur", onColumnResizeCancel);
  window.addEventListener("keydown", onColumnResizeKeyDown);
  event.preventDefault();
  event.stopPropagation();
}

function onTablePointerDown(event: PointerEvent) {
  if (isMobileList.value || resizeState || event.button !== 0 || event.pointerType === "touch") return;
  const target = event.target;
  if (!(target instanceof Element)) return;
  const th = target.closest("th.el-table__cell");
  if (!(th instanceof HTMLElement) || !rootRef.value?.contains(th)) return;
  if (!th.closest(".el-table__header-wrapper") || th.classList.contains("st-data-table__no-resize")) return;
  const rect = th.getBoundingClientRect();
  if (event.clientX < rect.right - COLUMN_RESIZE_HIT_LEFT || event.clientX > rect.right + COLUMN_RESIZE_HIT_RIGHT) {
    return;
  }
  const info = headerColumnAt(th);
  if (!info) return;
  startColumnResize(event, info.column, th, rect.width);
}

function resetColumnWidths() {
  if (typeof window === "undefined" || !props.columnResizeKey) return;
  try {
    window.localStorage.removeItem(columnWidthStorageKey("desktop"));
    window.localStorage.removeItem(columnWidthStorageKey("tablet"));
  } catch {
    // localStorage 不可用时仅重置当前状态
  }
  columnWidths.value = {};
  hasStoredColumnWidths.value = false;
  void nextTick(() => tableRef.value?.doLayout?.());
}

function numericWidth(value: unknown, fallback = 80): number {
  if (typeof value === "number" && Number.isFinite(value) && value > 0) return value;
  if (typeof value === "string") {
    const parsed = Number.parseFloat(value);
    if (Number.isFinite(parsed) && parsed > 0) return parsed;
  }
  return fallback;
}

function allocateColumnWidths(
  entries: Array<{ base: number; max: number | null; grow: number; locked: boolean }>,
  available: number,
): number[] {
  const widths = entries.map((entry) => entry.base);
  const totalBase = widths.reduce((sum, width) => sum + width, 0);
  let remaining = available - totalBase;
  if (remaining <= 0) return widths;
  const caps = entries.map((entry) => {
    if (entry.locked || entry.grow <= 0) return 0;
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
    const unlocked: number[] = [];
    for (let index = 0; index < entries.length; index++) {
      const entry = entries[index]!;
      if (entry.locked) continue;
      unlocked.push(index);
      if (entry.grow > 0) growable.push(index);
    }
    const targets = growable.length > 0 ? growable : unlocked;
    if (targets.length === 0) return widths;
    let totalWeight = 0;
    if (growable.length > 0) {
      for (const index of growable) totalWeight += entries[index]!.grow;
    } else {
      totalWeight = targets.length;
    }
    for (const index of targets) {
      const weight = growable.length > 0 ? entries[index]!.grow : 1;
      widths[index] = (widths[index] ?? 0) + remaining * (weight / totalWeight);
    }
  }
  return widths;
}

const displayColumns = computed<DataTableColumn<T>[]>(() => {
  const savedWidths = columnWidths.value;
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
  if (isMobileList.value || containerWidth.value <= 0) {
    return mapped.map((column) => {
      const saved = savedWidths[column.key];
      if (saved) return { ...column, width: saved, minWidth: undefined };
      return column;
    });
  }
  const hasExpanded = typeof slots.expanded === "function";
  const available = containerWidth.value - (hasExpanded ? 1 : 0);
  if (available <= 64) return mapped;
  const entries = mapped.map((column) => {
    const saved = savedWidths[column.key];
    const base = saved ?? Math.max(MIN_COLUMN_WIDTH, numericWidth(column.width ?? column.minWidth, MIN_COLUMN_WIDTH));
    const max = saved
      ? base
      : column.maxWidth !== undefined
        ? Math.max(base, numericWidth(column.maxWidth, base))
        : null;
    const grow = saved ? 0 : column.grow ?? 1;
    return { base, max, grow, locked: Boolean(saved) };
  });
  const baseTotal = entries.reduce((sum, entry) => sum + entry.base, 0);
  const resolved = allocateColumnWidths(entries, available);
  const rounded = resolved.map((width) => Math.max(MIN_COLUMN_WIDTH, Math.round(width)));
  const adjustable: number[] = [];
  for (let index = 0; index < entries.length; index++) {
    if (!entries[index]!.locked) adjustable.push(index);
  }
  let diff =
    adjustable.length > 0 && baseTotal <= available + 0.5
      ? Math.round(available) - rounded.reduce((sum, width) => sum + width, 0)
      : 0;
  for (let step = 0; diff !== 0 && step < adjustable.length * 8; step++) {
    const index = adjustable[step % adjustable.length]!;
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

const fillerColumnWidth = computed(() => {
  if (isMobileList.value || containerWidth.value <= 0 || displayColumns.value.length === 0) return 0;
  const hasExpanded = typeof slots.expanded === "function";
  const available = containerWidth.value - (hasExpanded ? 1 : 0);
  if (available <= 64) return 0;
  const total = displayColumns.value.reduce(
    (sum, column) => sum + numericWidth(column.width ?? column.minWidth, MIN_COLUMN_WIDTH),
    0,
  );
  const leftover = Math.round(available - total);
  return leftover > 1 ? leftover : 0;
});

const fillerColumnIndex = computed(() => {
  const index = displayColumns.value.findIndex((column) => column.fixed === "right");
  return index >= 0 ? index : displayColumns.value.length;
});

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
  [() => props.columnResizeKey, resizeMode],
  () => {
    loadColumnWidths();
    void nextTick(() => tableRef.value?.doLayout?.());
  },
  { immediate: true, flush: "post" },
);

let registeredResizeKey = "";

watch(
  [() => props.columnResizeKey, hasStoredColumnWidths, isMobileList],
  ([key, hasCustom, mobileList]) => {
    if (registeredResizeKey && registeredResizeKey !== key) {
      unregisterColumnResize(registeredResizeKey);
      registeredResizeKey = "";
    }
    if (!key) return;
    registerColumnResize(key, { hasCustomWidths: hasCustom && !mobileList, reset: resetColumnWidths });
    registeredResizeKey = key;
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  stopColumnResize(false);
  if (registeredResizeKey) {
    unregisterColumnResize(registeredResizeKey);
    registeredResizeKey = "";
  }
});

watch(
  [() => props.rows, () => props.columns, viewportWidth, () => props.fill, showSkeleton],
  async () => {
    await nextTick();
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

function isColumnResizable(column: DataTableColumn<T>, index: number): boolean {
  return column.resizable !== false && index < displayColumns.value.length - 1;
}

function headerCellClass(column: DataTableColumn<T>, index: number): string {
  const classes = [column.thClass ?? ""];
  if (!isColumnResizable(column, index)) classes.push("st-data-table__no-resize");
  return classes.filter(Boolean).join(" ");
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
    @pointerdown="onTablePointerDown"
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
        label-class-name="st-data-table__no-resize"
      >
        <template #default="scope">
          <template v-if="scope.$index >= 0">
            <slot name="expanded" :row="scope.row" :index="scope.$index" />
          </template>
        </template>
      </el-table-column>
      <template v-for="(column, index) in displayColumns" :key="column.key">
        <el-table-column
          v-if="fillerColumnWidth > 0 && index === fillerColumnIndex"
          :width="fillerColumnWidth"
          :resizable="false"
          class-name="st-data-table__filler-col"
          label-class-name="st-data-table__filler-col st-data-table__no-resize"
        />
        <el-table-column
          :prop="column.key"
          :label="column.label"
          :align="alignValue(column.align)"
          :header-align="alignValue(column.align)"
          :fixed="column.fixed"
          :resizable="false"
          :width="column.width"
          :min-width="column.minWidth"
          :class-name="column.tdClass"
          :label-class-name="headerCellClass(column, index)"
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
      </template>
      <el-table-column
        v-if="fillerColumnWidth > 0 && fillerColumnIndex >= displayColumns.length"
        :width="fillerColumnWidth"
        :resizable="false"
        class-name="st-data-table__filler-col"
        label-class-name="st-data-table__filler-col st-data-table__no-resize"
      />
      <template #empty>
        <slot name="empty">{{ emptyLabel }}</slot>
      </template>
    </el-table>
  </div>
</template>

<style scoped>
.st-data-table {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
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
