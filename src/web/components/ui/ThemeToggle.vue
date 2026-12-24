<script setup lang="ts">
import { t } from "@shared/i18n";
import { Monitor, Moon, Sun } from "lucide-vue-next";
import { computed } from "vue";
import {
  getRequestedThemePreference,
  setThemePreference,
  themePreference,
  type ThemePreference,
} from "../../theme";

withDefaults(defineProps<{ withLabel?: boolean }>(), { withLabel: false });

const ORDER: ThemePreference[] = ["system", "light", "dark"];
const OPTIONS = computed<Array<{ value: ThemePreference; label: string; icon: typeof Monitor }>>(() => [
  { value: "system", label: t("跟随系统"), icon: Monitor },
  { value: "light", label: t("浅色"), icon: Sun },
  { value: "dark", label: t("深色"), icon: Moon },
]);

const currentOption = computed(
  () => OPTIONS.value.find((item) => item.value === themePreference.value) ?? OPTIONS.value[0]!,
);
const iconTitle = computed(() =>
  t("当前主题：{theme}，点击切换", { theme: currentOption.value.label }),
);

function cycle(event: MouseEvent) {
  const current = getRequestedThemePreference();
  const index = ORDER.indexOf(current);
  const next = ORDER[(index + 1) % ORDER.length];
  if (next) setThemePreference(next, event);
}
</script>

<template>
  <el-button
    class="st-theme-icon-btn"
    :class="{ 'st-theme-icon-btn--with-label': withLabel }"
    :title="iconTitle"
    :aria-label="iconTitle"
    @click="cycle"
  >
    <span class="st-theme-icon-btn__inner">
      <component :is="currentOption.icon" class="st-theme-icon-btn__ico" :stroke-width="1.7" aria-hidden="true" />
      <span v-if="withLabel" class="st-theme-icon-btn__label">{{ currentOption.label }}</span>
    </span>
  </el-button>
</template>

<style scoped>
.st-theme-icon-btn {
  display: inline-grid;
  place-items: center;
  width: 34px;
  height: 34px;
  padding: 0;
  margin-left: 0;
  border: 1px solid transparent;
  border-radius: 50%;
  background: transparent;
  color: var(--st-ink-2);
  box-shadow: none;
  cursor: pointer;
  transition:
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    transform var(--st-t-fast) var(--st-ease);
}

@media (hover: hover) and (pointer: fine) {
  .st-theme-icon-btn:hover {
    color: var(--st-ink);
    background: var(--st-bg-soft);
    border-color: var(--st-line);
  }
}

.st-theme-icon-btn:active {
  transform: scale(0.92);
}

.st-theme-icon-btn:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}

.st-theme-icon-btn__ico {
  display: block;
  width: 17px;
  height: 17px;
}

.st-theme-icon-btn__inner {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-width: 0;
  line-height: 1;
}

.st-theme-icon-btn--with-label {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: auto;
  height: 36px;
  padding: 0 10px;
  border-radius: 10px;
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
}

.st-theme-icon-btn__label {
  display: inline-block;
  white-space: nowrap;
}
</style>
