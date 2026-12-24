<script setup lang="ts">
import { Languages, ChevronDown, Check } from "lucide-vue-next";
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { locale, localeLanguageName, setLocale, t, type Locale } from "@shared/i18n";

const options = computed<Array<{ value: Locale; label: string; nativeLabel: string }>>(() => [
  { value: "zh", label: t("中文"), nativeLabel: t("简体中文") },
  { value: "en", label: t("英文"), nativeLabel: t("English") },
]);
const selectedLabel = computed(() => localeLanguageName(locale.value));
const buttonTitle = computed(() => t("当前语言：{current}", { current: selectedLabel.value }));
const menuOpen = ref(false);
const menuRef = ref<HTMLElement | null>(null);
const controlRef = ref<HTMLElement | null>(null);
const triggerRef = ref<HTMLButtonElement | null>(null);

function closeMenu() {
  menuOpen.value = false;
}

function selectLanguage(value: Locale) {
  setLocale(value);
  closeMenu();
  triggerRef.value?.focus();
}

function onDocumentPointerDown(event: PointerEvent) {
  if (!menuOpen.value) return;
  const target = event.target;
  if (target instanceof Node && !controlRef.value?.contains(target)) {
    closeMenu();
  }
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && menuOpen.value) {
    event.preventDefault();
    closeMenu();
    triggerRef.value?.focus();
  }
}

watch(menuOpen, (open) => {
  if (typeof document === "undefined") return;
  if (open) {
    document.addEventListener("pointerdown", onDocumentPointerDown);
    document.addEventListener("keydown", onKeydown);
  } else {
    document.removeEventListener("pointerdown", onDocumentPointerDown);
    document.removeEventListener("keydown", onKeydown);
  }
});

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDocumentPointerDown);
  document.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div ref="controlRef" class="st-locale-control">
    <el-button
      ref="triggerRef"
      class="st-locale-btn"
      native-type="button"
      :title="buttonTitle"
      :aria-label="buttonTitle"
      aria-haspopup="listbox"
      :aria-expanded="menuOpen"
      aria-controls="locale-options"
      @click="menuOpen = !menuOpen"
      @keydown.down.prevent="menuOpen = true"
      @keydown.enter.prevent="menuOpen = !menuOpen"
      @keydown.space.prevent="menuOpen = !menuOpen"
    >
      <Languages class="st-locale-btn__ico" :stroke-width="1.8" aria-hidden="true" />
      <span class="st-locale-btn__label">{{ selectedLabel }}</span>
      <ChevronDown class="st-locale-btn__chevron" aria-hidden="true" />
    </el-button>
    <div
      v-if="menuOpen"
      id="locale-options"
      ref="menuRef"
      class="st-locale-menu"
      role="listbox"
      :aria-label="t('选择语言')"
    >
      <button
        v-for="option in options"
        :key="option.value"
        type="button"
        class="st-locale-option"
        role="option"
        :aria-selected="locale === option.value"
        @click="selectLanguage(option.value)"
      >
        <span class="st-locale-option__name">{{ option.label }}</span>
        <span class="st-locale-option__native">{{ option.nativeLabel }}</span>
        <Check v-if="locale === option.value" class="st-locale-option__check" aria-hidden="true" />
      </button>
    </div>
  </div>
</template>

<style scoped>
.st-locale-control {
  position: relative;
  display: inline-flex;
  flex: none;
  align-items: center;
  min-width: 0;
}

.st-locale-btn.el-button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-width: 0;
  min-height: 36px;
  height: 36px;
  padding: 0 10px;
  margin-left: 0;
  border: 1px solid transparent;
  border-radius: 10px;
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

.st-locale-btn.el-button[aria-expanded="true"] {
  color: var(--st-ink, var(--pub-ink));
  background: var(--st-bg-soft, var(--pub-panel-bg));
  border-color: var(--st-line, var(--pub-line));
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

.st-locale-btn__ico,
.st-locale-btn__chevron {
  display: block;
  flex: none;
}

.st-locale-btn__ico {
  width: 15px;
  height: 15px;
}

.st-locale-btn__chevron {
  width: 13px;
  height: 13px;
  opacity: 0.72;
}

.st-locale-btn__label {
  display: inline-block;
  white-space: nowrap;
}

.st-locale-menu {
  position: absolute;
  z-index: 1200;
  top: calc(100% + 8px);
  right: 0;
  display: grid;
  gap: 3px;
  width: max-content;
  min-width: 168px;
  max-width: min(224px, calc(100vw - 24px));
  padding: 5px;
  border: 1px solid var(--st-line, var(--pub-line));
  border-radius: 12px;
  background: var(--st-bg, var(--pub-card-bg));
  box-shadow: 0 12px 28px -14px color-mix(in srgb, var(--st-ink) 28%, transparent);
}

.st-locale-option {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto 16px;
  align-items: center;
  gap: 8px;
  min-width: 0;
  min-height: 40px;
  padding: 6px 9px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2, var(--pub-ink-2));
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition:
    color 0.16s ease,
    background-color 0.16s ease,
    border-color 0.16s ease;
}

.st-locale-option[aria-selected="true"] {
  border-color: var(--st-brand-line, var(--pub-line-strong));
  background: var(--st-brand-soft, var(--pub-accent-fog));
  color: var(--st-brand-text, var(--pub-accent-strong));
}

@media (hover: hover) and (pointer: fine) {
  .st-locale-option:hover {
    background: var(--st-bg-soft, var(--pub-panel-bg));
    color: var(--st-ink, var(--pub-ink));
  }
}

.st-locale-option:focus-visible {
  outline: 2px solid var(--st-brand, var(--pub-accent));
  outline-offset: 1px;
}

.st-locale-option__name {
  min-width: 0;
  color: var(--st-ink, var(--pub-ink));
  font-size: 12px;
  font-weight: 650;
  line-height: 1.35;
}

.st-locale-option__native {
  color: var(--st-ink-3, var(--pub-muted));
  font-size: 11px;
  line-height: 1.35;
  white-space: nowrap;
}

.st-locale-option__check {
  width: 14px;
  height: 14px;
  justify-self: end;
  color: var(--st-brand-text, var(--pub-accent-strong));
}

@media (max-width: 639px) {
  .st-locale-btn.el-button {
    min-width: 36px;
    padding: 0 8px;
  }

  .st-locale-btn__label {
    max-width: 64px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .st-locale-menu {
    min-width: 156px;
  }
}
</style>
