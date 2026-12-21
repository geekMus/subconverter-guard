import { ref, watch } from "vue";

export const TABLE_PAGE_SIZES: number[] = [10, 20, 50, 100];
const DEFAULT_PAGE_SIZE = 10;
const STORAGE_KEY = "sg_table_page_size";

function normalizePageSize(value: unknown): number {
  const parsed = Number(value);
  return TABLE_PAGE_SIZES.includes(parsed) ? parsed : DEFAULT_PAGE_SIZE;
}

export function useTablePageSize() {
  let initial = DEFAULT_PAGE_SIZE;
  try {
    if (typeof window !== "undefined") {
      initial = normalizePageSize(window.localStorage.getItem(STORAGE_KEY));
    }
  } catch {
    // localStorage 不可用时使用默认值
  }
  const pageSize = ref(initial);
  watch(pageSize, (value) => {
    try {
      if (typeof window !== "undefined") {
        window.localStorage.setItem(STORAGE_KEY, String(value));
      }
    } catch {
      // 忽略持久化失败，本次页面仍正常生效
    }
  });
  return pageSize;
}
