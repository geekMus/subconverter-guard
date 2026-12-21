<script setup lang="ts" generic="T">
import { computed } from "vue";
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
  "after-row": (slotProps: { row: T; index: number }) => any;
  "after-rows": () => any;
  empty: () => any;
}>();

const showSkeleton = computed(() => props.loading && props.rows.length === 0);
const isEmpty = computed(() => props.empty ?? props.rows.length === 0);

function alignClass(align?: string): string {
  if (align === "right") return "text-right";
  if (align === "center") return "text-center";
  return "";
}

function rowClassFor(row: T): string {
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

function onRowKeydown(event: KeyboardEvent, row: T) {
  if (!props.clickableRows) return;
  if (event.key === "Enter" || event.key === " ") {
    event.preventDefault();
    emit("row-click", row);
  }
}
</script>

<template>
  <div class="st-data-table" role="region" :aria-label="label">
    <div class="st-data-table__scroll" :class="scrollClass">
      <table
        class="st-table st-data-table__table"
        :class="[tableClass, { 'st-data-table__table--empty': isEmpty && !showSkeleton }]"
      >
        <thead>
          <tr>
            <th
              v-for="column in columns"
              :key="column.key"
              scope="col"
              :class="[column.thClass, alignClass(column.align)]"
              :style="column.width ? { width: column.width } : undefined"
            >
              <slot v-if="slots[`head-${column.key}`]" :name="`head-${column.key}`" :column="column" />
              <slot v-else name="head" :column="column">{{ column.label }}</slot>
            </th>
          </tr>
        </thead>
        <tbody v-if="showSkeleton">
          <tr v-for="index in skeletonRows" :key="`sk-${index}`" aria-hidden="true">
            <td v-for="column in columns" :key="column.key" :class="[column.tdClass, alignClass(column.align)]">
              <span
                class="st-skeleton st-data-table__skeleton"
                :class="{ 'st-data-table__skeleton--end': column.align === 'right' }"
              />
            </td>
          </tr>
        </tbody>
        <tbody v-else>
          <tr v-if="isEmpty">
            <td :colspan="columns.length" class="st-data-table__empty">
              <slot name="empty">{{ emptyText }}</slot>
            </td>
          </tr>
          <template v-else>
            <template v-for="(row, index) in rows" :key="rowKey(row, index)">
              <tr
                class="st-table__row"
                :class="[rowClassFor(row), { 'st-data-table__row--clickable': clickableRows }]"
                v-bind="{
                  ...(rowAttrs?.(row) ?? {}),
                  ...(clickableRows ? { tabindex: 0 } : {}),
                }"
                @click="onRowClick(row)"
                @keydown="onRowKeydown($event, row)"
              >
                <td
                  v-for="column in columns"
                  :key="column.key"
                  :class="[column.tdClass, alignClass(column.align)]"
                >
                  <slot
                    :name="`cell-${column.key}`"
                    :row="row"
                    :index="index"
                    :value="cellValue(row, column)"
                  >
                    {{ cellValue(row, column) }}
                  </slot>
                </td>
              </tr>
              <slot name="after-row" :row="row" :index="index" />
            </template>
            <slot name="after-rows" />
          </template>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.st-data-table {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-height: 0;
}
.st-data-table__scroll {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
  overscroll-behavior: contain;
  background: var(--st-bg);
}
.st-data-table__table {
  width: 100%;
}
.st-data-table__table--empty {
  height: 100%;
}
.st-data-table__table--empty tbody tr {
  height: 100%;
}
.st-data-table__table--empty .st-data-table__empty {
  padding: 0 !important;
  vertical-align: middle;
}
.st-data-table__row--clickable {
  cursor: pointer;
}
.st-data-table__skeleton {
  display: block;
  height: 14px;
  width: 96px;
  border-radius: 999px;
}
.st-data-table__skeleton--end {
  margin-left: auto;
  width: 56px;
}
</style>
