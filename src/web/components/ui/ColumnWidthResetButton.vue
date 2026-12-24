<script setup lang="ts">
import { t } from "@shared/i18n";
import { RotateCcw } from "lucide-vue-next";
import { computed } from "vue";
import { getColumnResize } from "../../tableColumnResize";
import UiButton from "./UiButton.vue";

const props = withDefaults(
  defineProps<{
    columnResizeKey: string;
    variant?: "quiet" | "ghost";
    size?: "sm" | "md";
  }>(),
  { variant: "quiet", size: "sm" },
);

const entry = computed(() => getColumnResize(props.columnResizeKey));
const visible = computed(() => Boolean(entry.value?.hasCustomWidths));

function reset() {
  entry.value?.reset();
}
</script>

<template>
  <UiButton
    v-if="visible"
    class="st-table-reset-widths"
    :variant="variant"
    :size="size"
    :title="t('重置列宽')"
    :aria-label="t('重置列宽')"
    @click="reset"
  >
    <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
    {{ t("重置列宽") }}
  </UiButton>
</template>
