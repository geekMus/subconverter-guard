import { computed, ref, type ComputedRef } from "vue";
import type { DataTableColumn } from "./components/ui/dataTable";

const STORAGE_PREFIX = "sg_table_columns:";

function defaultHiddenKeys<T>(columns: DataTableColumn<T>[]): string[] {
  return columns.filter((column) => column.defaultHidden).map((column) => column.key);
}

function sameKeys(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  const set = new Set(a);
  return b.every((key) => set.has(key));
}

function readStoredHiddenKeys(tableKey: string, defaults: string[]): string[] {
  if (typeof window === "undefined") return [...defaults];
  try {
    const raw = window.localStorage.getItem(STORAGE_PREFIX + tableKey);
    if (raw === null) return [...defaults];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [...defaults];
    return parsed.filter((key): key is string => typeof key === "string");
  } catch {
    return [...defaults];
  }
}

export function useTableColumns<T>(tableKey: string, allColumns: ComputedRef<DataTableColumn<T>[]>) {
  const hiddenColumns = ref<string[]>(readStoredHiddenKeys(tableKey, defaultHiddenKeys(allColumns.value)));
  const hiddenSet = computed(() => new Set(hiddenColumns.value));
  const visibleColumns = computed(() => allColumns.value.filter((column) => !hiddenSet.value.has(column.key)));
  const defaultHidden = computed(() => defaultHiddenKeys(allColumns.value));

  function persist() {
    if (typeof window === "undefined") return;
    try {
      window.localStorage.setItem(STORAGE_PREFIX + tableKey, JSON.stringify(hiddenColumns.value));
    } catch {
      // localStorage 不可用时仅在本次会话生效
    }
  }

  function toggleColumn(key: string) {
    const next = new Set(hiddenColumns.value);
    if (next.has(key)) {
      next.delete(key);
    } else {
      const remainingVisible = allColumns.value.filter((column) => column.key === key || !next.has(column.key)).length - 1;
      if (remainingVisible <= 0) return;
      next.add(key);
    }
    hiddenColumns.value = Array.from(next);
    persist();
  }

  function resetColumns() {
    hiddenColumns.value = [...defaultHidden.value];
    if (typeof window === "undefined") return;
    try {
      window.localStorage.removeItem(STORAGE_PREFIX + tableKey);
    } catch {
      // ignore
    }
  }

  const isDefaultColumns = computed(() => sameKeys(hiddenColumns.value, defaultHidden.value));

  return { hiddenColumns, visibleColumns, toggleColumn, resetColumns, isDefaultColumns };
}
