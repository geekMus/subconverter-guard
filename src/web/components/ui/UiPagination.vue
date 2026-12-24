<script setup lang="ts">
import { locale, localeTag, t } from "@shared/i18n";
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { TABLE_PAGE_SIZES } from "../../tablePageSize";
import ColumnWidthResetButton from "./ColumnWidthResetButton.vue";

const props = withDefaults(
  defineProps<{
    total: number;
    page: number;
    pageSize: number;
    unit?: string;
    disabled?: boolean;
    columnResizeKey?: string;
  }>(),
  {
    unit: "",
    disabled: false,
    columnResizeKey: "",
  },
);

const emit = defineEmits<{
  "update:page": [page: number];
  "update:pageSize": [pageSize: number];
}>();

const pageCount = computed(() => Math.max(1, Math.ceil(props.total / Math.max(1, props.pageSize))));
const safePage = computed(() => Math.min(Math.max(1, props.page), pageCount.value));
const root = ref<HTMLElement | null>(null);
const effectiveUnit = computed(() => props.unit.trim() || t("条记录"));

function labelPageSizeSelect() {
  root.value
    ?.querySelectorAll<HTMLInputElement>(".el-pagination__sizes .el-select__input")
    .forEach((input) => {
      if (!input.getAttribute("aria-label")) input.setAttribute("aria-label", t("每页条数"));
    });
}

onMounted(() => void nextTick(labelPageSizeSelect));
watch(
  [() => props.total, () => props.page, () => props.pageSize, locale],
  () => void nextTick(labelPageSizeSelect),
);

function onCurrentChange(value: number) {
  emit("update:page", value);
}
function onSizeChange(value: number) {
  emit("update:pageSize", value);
}
</script>

<template>
  <div ref="root" class="st-table-footer">
    <span class="st-table-total">
      {{ t("共") }} <strong class="mono">{{ total.toLocaleString(localeTag()) }}</strong> {{ effectiveUnit }}
    </span>
    <div class="st-table-footer-main">
      <ColumnWidthResetButton v-if="columnResizeKey" :column-resize-key="columnResizeKey" />
      <el-pagination
        class="st-pagination st-table-pagination"
        background
        layout="sizes, slot, prev, pager, next"
        :current-page="safePage"
        :page-size="pageSize"
        :page-sizes="TABLE_PAGE_SIZES"
        :pager-count="5"
        :total="total"
        :disabled="disabled"
        @current-change="onCurrentChange"
        @size-change="onSizeChange"
      >
        <span class="st-page-indicator">{{ safePage }} / {{ pageCount }}</span>
      </el-pagination>
    </div>
  </div>
</template>
