<script setup lang="ts">
import { computed } from "vue";
import { TABLE_PAGE_SIZES } from "../../tablePageSize";

const props = withDefaults(
  defineProps<{
    total: number;
    page: number;
    pageSize: number;
    unit?: string;
    disabled?: boolean;
  }>(),
  {
    unit: "条记录",
    disabled: false,
  },
);

const emit = defineEmits<{
  "update:page": [page: number];
  "update:pageSize": [pageSize: number];
}>();

const pageCount = computed(() => Math.max(1, Math.ceil(props.total / Math.max(1, props.pageSize))));
const safePage = computed(() => Math.min(Math.max(1, props.page), pageCount.value));

function onCurrentChange(value: number) {
  emit("update:page", value);
}
function onSizeChange(value: number) {
  emit("update:pageSize", value);
}
</script>

<template>
  <div class="st-table-footer">
    <span class="st-table-total">
      共 <strong class="mono">{{ total.toLocaleString() }}</strong> {{ unit }}
    </span>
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
</template>
