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
let resizeObserver: ResizeObserver | null = null;
let fillRaf: number | null = null;

function onResize() {
  viewportWidth.value = window.innerWidth;
  scheduleFill();
}

function updateFillHeight() {
  if (!props.fill || isMobileList.value) return;
  const root = rootRef.value;
  if (!root) return;
  const next = Math.round(root.getBoundingClientRect().height);
  if (next > 0 && next !== fillHeight.value) fillHeight.value = next;
}

function scheduleFill() {
  if (typeof window === "undefined" || fillRaf !== null) return;
  fillRaf = window.requestAnimationFrame(() => {
    fillRaf = null;
    updateFillHeight();
  });
}

function observeFill() {
  resizeObserver?.disconnect();
  resizeObserver = null;
  if (!props.fill || !rootRef.value || typeof ResizeObserver === "undefined") return;
  resizeObserver = new ResizeObserver(() => scheduleFill());
  resizeObserver.observe(rootRef.value);
}

onMounted(() => {
  window.addEventListener("resize", onResize, { passive: true });
  void nextTick(() => {
    observeFill();
    updateFillHeight();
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
const tableHeight = computed<number | undefined>(() =>
  props.fill && !isMobileList.value && fillHeight.value > 0 ? fillHeight.value : undefined,
);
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
}

watch(
  [() => props.expandedRowKeys, () => props.rows, () => Boolean(slots.expanded)],
  () => {
    void syncExpandedRows();
  },
  { immediate: true, deep: true, flush: "post" },
);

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
