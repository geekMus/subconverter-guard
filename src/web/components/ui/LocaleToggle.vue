<script setup lang="ts">
import { Languages } from "lucide-vue-next";
import { computed } from "vue";
import { locale, localeLanguageName, t, toggleLocale } from "@shared/i18n";

const targetLabel = computed(() => (locale.value === "en" ? localeLanguageName("zh") : "EN"));
const buttonTitle = computed(() =>
  t("当前语言：{current}，点击切换为{target}", {
    current: localeLanguageName(locale.value),
    target: localeLanguageName(locale.value === "en" ? "zh" : "en"),
  }),
);
</script>

<template>
  <el-button
    class="st-locale-btn"
    native-type="button"
    :title="buttonTitle"
    :aria-label="buttonTitle"
    @click="toggleLocale"
  >
    <Languages class="st-locale-btn__ico" :stroke-width="1.8" aria-hidden="true" />
    <span class="st-locale-btn__label">{{ targetLabel }}</span>
  </el-button>
</template>

<style scoped>
.st-locale-btn.el-button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-width: 0;
  height: 34px;
  padding: 0 10px;
  margin-left: 0;
  border: 1px solid transparent;
  border-radius: 999px;
  background: transparent;
  color: var(--st-ink-2, var(--pub-ink-2));
  box-shadow: none;
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
  cursor: pointer;
  transition:
    color 0.18s ease,
    background-color 0.18s ease,
    border-color 0.18s ease;
}

@media (hover: hover) and (pointer: fine) {
  .st-locale-btn.el-button:hover {
    color: var(--st-ink, var(--pub-ink));
    background: var(--st-bg-soft, var(--pub-panel-bg));
    border-color: var(--st-line, var(--pub-line));
  }
}

.st-locale-btn.el-button:focus-visible {
  outline: 2px solid var(--st-brand, var(--pub-accent));
  outline-offset: 2px;
}

.st-locale-btn__ico {
  display: block;
  width: 15px;
  height: 15px;
  flex: none;
}

.st-locale-btn__label {
  display: inline-block;
  white-space: nowrap;
}
</style>
