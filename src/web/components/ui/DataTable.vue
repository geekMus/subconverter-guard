<script setup lang="ts" generic="T">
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
    scrollClass?: string;
    tableClass?: string;
    maxHeight?: string | number;
    minRows?: number;
    maxRows?: number;
    expandedRowKeys?: Array<string | number>;
  }>(),
  {
    loading: false,
    skeletonRows: 4,
    empty: undefined,
    emptyText: "暂无数据",
    clickableRows: false,
    rowClass: "",
    rowAttrs: undefined,
    scrollClass: "",
    tableClass: "",
    maxHeight: undefined,
    minRows: 5,
    maxRows: 10,
    expandedRowKeys: undefined,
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
const rootRef = ref<HTMLElement | null>(null);
const measuredHeaderHeight = ref(40);
const measuredBodyHeight = ref(0);
let resizeObserver: ResizeObserver | null = null;
let measureRaf: number | null = null;

function onResize() {
  viewportWidth.value = window.innerWidth;
}

const estimateRowHeight = computed(() =>
  viewportWidth.value <= 639 ? 60 : viewportWidth.value <= 1023 ? 56 : 54,
);

function measureTable() {
  const root = rootRef.value;
  if (!root) return;
  const header = root.querySelector<HTMLElement>(".el-table__header-wrapper");
  const headerHeight = header ? header.getBoundingClientRect().height : 0;
  if (headerHeight > 0) {
    const nextHeader = Math.ceil(headerHeight);
    if (nextHeader !== measuredHeaderHeight.value) measuredHeaderHeight.value = nextHeader;
  }
  const rowEls = Array.from(root.querySelectorAll<HTMLElement>(".el-table__body tbody tr.el-table__row"));
  const heights = rowEls.map((row) => row.getBoundingClientRect().height).filter((height) => height > 0);
  const fallback = estimateRowHeight.value;
  const minRows = Math.max(1, props.minRows);
  const maxRows = Math.max(minRows, props.maxRows);
  let nextBody: number;
  if (heights.length === 0) {
    nextBody = fallback * minRows;
  } else if (heights.length > maxRows) {
    nextBody = heights.slice(0, maxRows).reduce((sum, height) => sum + height, 0);
  } else {
    const total = heights.reduce((sum, height) => sum + height, 0);
    const average = total / heights.length;
    nextBody = Math.max(total, average * minRows);
  }
  nextBody = Math.ceil(nextBody);
  if (Math.abs(nextBody - measuredBodyHeight.value) > 0.5) measuredBodyHeight.value = nextBody;
}

function scheduleMeasure() {
  if (typeof window === "undefined" || measureRaf !== null) return;
  measureRaf = window.requestAnimationFrame(() => {
    measureRaf = null;
    measureTable();
  });
}

function observeTableElements() {
  const root = rootRef.value;
  if (!root || typeof ResizeObserver === "undefined") return;
  if (!resizeObserver) resizeObserver = new ResizeObserver(() => scheduleMeasure());
  resizeObserver.disconnect();
  const body = root.querySelector<HTMLElement>(".el-table__body");
  const header = root.querySelector<HTMLElement>(".el-table__header-wrapper");
  if (body) resizeObserver.observe(body);
  if (header) resizeObserver.observe(header);
}

onMounted(() => {
  window.addEventListener("resize", onResize, { passive: true });
  void nextTick(() => {
    observeTableElements();
    measureTable();
  });
});
onBeforeUnmount(() => {
  window.removeEventListener("resize", onResize);
  resizeObserver?.disconnect();
  if (measureRaf !== null) window.cancelAnimationFrame(measureRaf);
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
  return false;
}

const visibleColumns = computed(() =>
  props.columns.filter((column) => columnVisibleAt(column, viewportWidth.value)),
);

const displayColumns = computed<DataTableColumn<T>[]>(() =>
  visibleColumns.value.map((column) => {
    if (viewportWidth.value <= 639) {
      return {
        ...column,
        width: column.mobileWidth ?? column.width,
        minWidth: column.mobileMinWidth ?? column.minWidth,
      };
    }
    if (viewportWidth.value <= 1023) {
      return {
        ...column,
        width: column.tabletWidth ?? column.width,
        minWidth: column.tabletMinWidth ?? column.minWidth,
      };
    }
    return column;
  }),
);

function rowKeyOf(row: T): string {
  const raw = typeof row === "object" && row !== null ? toRaw(row) : null;
  let index = props.rows.indexOf(row);
  if (index < 0 && raw) {
    index = props.rows.findIndex((item) => toRaw(item) === raw);
  }
  return String(props.rowKey(row, index >= 0 ? index : 0));
}

const showSkeleton = computed(() => props.loading && props.rows.length === 0);
const resolvedMaxHeight = computed<string | number | undefined>(() => {
  if (props.maxHeight !== undefined) return props.maxHeight;
  const raw = props.scrollClass ?? "";
  const px = raw.match(/max-h-\[(\d+)px\]/);
  if (px) return Number(px[1]);
  const scale = raw.match(/(?:^|\s)max-h-(\d+)(?:\s|$)/);
  if (scale) return Number(scale[1]) * 4;
  return undefined;
});
const tableHeight = computed<string | number | undefined>(() => {
  if (resolvedMaxHeight.value !== undefined) return undefined;
  const minRows = Math.max(1, props.minRows);
  const minimumBody = estimateRowHeight.value * minRows;
  const bodyHeight = Math.max(measuredBodyHeight.value, minimumBody);
  return Math.ceil(measuredHeaderHeight.value + bodyHeight);
});
const expandedKeys = computed<string[]>(() =>
  (props.expandedRowKeys ?? []).map((key) => String(key)),
);

const tableRef = ref<{
  toggleRowExpansion: (row: T, expanded?: boolean) => void;
} | null>(null);

async function syncExpandedRows() {
  await nextTick();
  const table = tableRef.value;
  if (!table || !slots.expanded) return;
  const keys = new Set(expandedKeys.value);
  for (const row of props.rows) {
    table.toggleRowExpansion(row, keys.has(rowKeyOf(row)));
  }
  await nextTick();
  scheduleMeasure();
}

watch(
  [() => props.expandedRowKeys, () => props.rows, () => Boolean(slots.expanded)],
  () => {
    void syncExpandedRows();
  },
  { immediate: true, deep: true, flush: "post" },
);

watch(
  [() => props.rows, () => props.columns, viewportWidth, showSkeleton],
  async () => {
    await nextTick();
    observeTableElements();
    scheduleMeasure();
  },
  { flush: "post" },
);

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
        <slot name="empty">{{ emptyText }}</slot>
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
      :max-height="resolvedMaxHeight"
      scrollbar-always-on
      :empty-text="emptyText"
      :row-class-name="rowClassFor"
      :class="['st-data-table__table', tableClass]"
      @row-click="onRowClick"
    >
      <el-table-column
        v-if="slots.expanded"
        type="expand"
        width="1"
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
        <slot name="empty">{{ emptyText }}</slot>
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
.st-data-table__table {
  flex: 1 1 auto;
  width: 100%;
  min-height: 0;
}
</style>
