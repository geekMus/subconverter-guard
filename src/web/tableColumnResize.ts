import { reactive } from "vue";

export interface ColumnResizeRegistryEntry {
  hasCustomWidths: boolean;
  reset: () => void;
}

const registry = reactive<Record<string, ColumnResizeRegistryEntry>>({});

export function registerColumnResize(key: string, entry: ColumnResizeRegistryEntry): void {
  if (!key) return;
  registry[key] = entry;
}

export function unregisterColumnResize(key: string): void {
  if (!key) return;
  delete registry[key];
}

export function getColumnResize(key: string): ColumnResizeRegistryEntry | undefined {
  return key ? registry[key] : undefined;
}
