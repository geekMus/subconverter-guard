<script setup lang="ts">
import { t } from "@shared/i18n";
import { CircleQuestionMark } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { POPUP_OFFSET } from "../web/popupOffset";

defineProps<{
  title: string;
  desc: string;
  example: string;
}>();

type HelpTrigger = "hover" | "focus" | "click";

const hoverCapable = ref(true);
let mediaQuery: MediaQueryList | null = null;

function syncHoverCapable() {
  hoverCapable.value = mediaQuery ? mediaQuery.matches : true;
}

const trigger = computed<HelpTrigger[]>(() =>
  hoverCapable.value ? ["hover", "focus"] : ["click"],
);

onMounted(() => {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
  mediaQuery = window.matchMedia("(hover: hover) and (pointer: fine)");
  syncHoverCapable();
  if (typeof mediaQuery.addEventListener === "function") {
    mediaQuery.addEventListener("change", syncHoverCapable);
  } else {
    mediaQuery.addListener(syncHoverCapable);
  }
});

onBeforeUnmount(() => {
  if (!mediaQuery) return;
  if (typeof mediaQuery.removeEventListener === "function") {
    mediaQuery.removeEventListener("change", syncHoverCapable);
  } else {
    mediaQuery.removeListener(syncHoverCapable);
  }
});
</script>

<template>
  <el-popover
    :trigger="trigger"
    placement="top"
    :width="276"
    :show-after="80"
    :hide-after="60"
    :offset="POPUP_OFFSET"
    popper-class="pub-help-popper"
  >
    <template #reference>
      <el-button
        class="pub-help-btn"
        native-type="button"
        circle
        :aria-label="t('查看「{title}」说明', { title })"
      >
        <CircleQuestionMark aria-hidden="true" />
      </el-button>
    </template>
    <div class="pub-help-card">
      <p class="pub-help-card__title">{{ title }}</p>
      <p class="pub-help-card__desc">{{ desc }}</p>
      <p class="pub-help-card__example">{{ t("示例：") }}<code>{{ example }}</code></p>
    </div>
  </el-popover>
</template>
