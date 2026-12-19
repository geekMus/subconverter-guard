<script setup lang="ts">
import { Monitor, Moon, Sun } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import {
  getRequestedThemePreference,
  setThemePreference,
  themePreference,
  type ThemePreference,
} from "../../theme";

const props = withDefaults(
  defineProps<{
    variant?: "icon" | "tabs";
    compact?: boolean;
  }>(),
  { variant: "icon", compact: false },
);

const ORDER: ThemePreference[] = ["system", "light", "dark"];
const OPTIONS: Array<{ value: ThemePreference; label: string; icon: typeof Monitor }> = [
  { value: "system", label: "跟随系统", icon: Monitor },
  { value: "light", label: "浅色", icon: Sun },
  { value: "dark", label: "深色", icon: Moon },
];

const tabsRef = ref<HTMLElement | null>(null);
const indicator = reactive({ x: 0, y: 0, w: 0, h: 0, ready: false });
let resizeObserver: ResizeObserver | null = null;

function updateIndicator() {
  const container = tabsRef.value;
  if (!container) return;
  const active = Array.from(
    container.querySelectorAll<HTMLElement>("button[data-theme-value]"),
  ).find((el) => el.dataset.themeValue === themePreference.value);
  if (!active) return;
  const cr = container.getBoundingClientRect();
  const ar = active.getBoundingClientRect();
  Object.assign(indicator, {
    x: ar.left - cr.left - container.clientLeft + container.scrollLeft,
    y: ar.top - cr.top - container.clientTop + container.scrollTop,
    w: ar.width,
    h: ar.height,
    ready: true,
  });
}

function scheduleUpdate() {
  void nextTick(() => requestAnimationFrame(updateIndicator));
}

watch(themePreference, scheduleUpdate);
watch(
  () => props.compact,
  () => scheduleUpdate(),
);

onMounted(() => {
  scheduleUpdate();
  if (typeof ResizeObserver !== "undefined" && tabsRef.value) {
    resizeObserver = new ResizeObserver(updateIndicator);
    resizeObserver.observe(tabsRef.value);
  }
  window.addEventListener("resize", updateIndicator);
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  window.removeEventListener("resize", updateIndicator);
});

const currentOption = computed(
  () =>
    OPTIONS.find((item) => item.value === themePreference.value) ?? {
      value: "system",
      label: "跟随系统",
      icon: Monitor,
    },
);
const iconTitle = computed(() => `主题：${currentOption.value.label}（点击切换）`);

function select(next: ThemePreference, event: MouseEvent) {
  if (next === getRequestedThemePreference()) return;
  setThemePreference(next, event);
}

function cycle(event: MouseEvent) {
  const current = getRequestedThemePreference();
  const index = ORDER.indexOf(current);
  const next = ORDER[(index + 1) % ORDER.length];
  if (next) select(next, event);
}

function onSegKeydown(event: KeyboardEvent, index: number) {
  const last = OPTIONS.length - 1;
  let nextIndex: number | null = null;
  if (event.key === "ArrowRight" || event.key === "ArrowDown") nextIndex = index === last ? 0 : index + 1;
  else if (event.key === "ArrowLeft" || event.key === "ArrowUp") nextIndex = index === 0 ? last : index - 1;
  else if (event.key === "Home") nextIndex = 0;
  else if (event.key === "End") nextIndex = last;
  if (nextIndex === null) return;
  event.preventDefault();
  const next = OPTIONS[nextIndex];
  if (!next) return;
  const buttons = Array.from(
    tabsRef.value?.querySelectorAll<HTMLButtonElement>("button[data-theme-value]") ?? [],
  );
  buttons[nextIndex]?.focus();
  if (next.value !== themePreference.value) select(next.value, event as unknown as MouseEvent);
}
</script>

<template>
  <div
    v-if="variant === 'tabs'"
    ref="tabsRef"
    class="st-theme-tabs"
    :class="{
      'st-theme-tabs--compact': compact,
      'st-theme-tabs--ready': indicator.ready,
    }"
    role="radiogroup"
    aria-label="主题"
  >
    <span
      class="st-theme-tabs__indicator"
      :style="{
        opacity: indicator.ready ? 1 : 0,
        transform: `translate(${indicator.x}px, ${indicator.y}px)`,
        width: `${indicator.w}px`,
        height: `${indicator.h}px`,
      }"
      aria-hidden="true"
    />
    <button
      v-for="(item, index) in OPTIONS"
      :key="item.value"
      type="button"
      role="radio"
      :aria-checked="themePreference === item.value"
      :tabindex="themePreference === item.value ? 0 : -1"
      class="st-theme-tabs__seg"
      :class="{ 'st-theme-tabs__seg--on': themePreference === item.value }"
      :data-theme-value="item.value"
      :title="item.label"
      @click="select(item.value, $event)"
      @keydown="onSegKeydown($event, index)"
    >
      <component :is="item.icon" class="st-theme-tabs__ico" :stroke-width="1.7" aria-hidden="true" />
      <span class="st-theme-tabs__label">{{ item.label }}</span>
    </button>
  </div>

  <button
    v-else
    type="button"
    class="st-theme-icon-btn"
    :title="iconTitle"
    :aria-label="iconTitle"
    @click="cycle"
  >
    <component :is="currentOption.icon" class="st-theme-icon-btn__ico" :stroke-width="1.7" aria-hidden="true" />
  </button>
</template>

<style scoped>
.st-theme-tabs {
  position: relative;
  isolation: isolate;
  display: flex;
  width: 100%;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg-sink);
}

.st-theme-tabs__indicator {
  position: absolute;
  top: 0;
  left: 0;
  z-index: 0;
  border-radius: 8px;
  background: var(--st-brand-soft);
  pointer-events: none;
  will-change: transform, width, height;
}

.st-theme-tabs--ready .st-theme-tabs__indicator {
  transition:
    transform var(--st-slide-duration) var(--st-slide-ease),
    width var(--st-slide-duration) var(--st-slide-ease),
    height var(--st-slide-duration) var(--st-slide-ease);
}

.st-theme-tabs__seg {
  position: relative;
  z-index: 1;
  display: inline-flex;
  flex: 1 1 0;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-width: 0;
  height: 34px;
  padding: 0 8px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  font: inherit;
  font-size: 0.78rem;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}

.st-theme-tabs__seg:hover {
  color: var(--st-ink);
  background: var(--st-bg-soft);
}

.st-theme-tabs__seg--on,
.st-theme-tabs__seg--on:hover {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-theme-tabs--ready .st-theme-tabs__seg--on,
.st-theme-tabs--ready .st-theme-tabs__seg--on:hover {
  background: transparent;
}

.st-theme-tabs__seg:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-theme-tabs__ico {
  flex: none;
  width: 15px;
  height: 15px;
}

.st-theme-tabs__label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.st-theme-tabs--compact .st-theme-tabs__seg {
  height: 30px;
  padding: 0 4px;
}

.st-theme-tabs--compact .st-theme-tabs__label {
  display: none;
}

.st-theme-tabs--compact .st-theme-tabs__ico {
  width: 16px;
  height: 16px;
}

.st-theme-icon-btn {
  display: inline-grid;
  place-items: center;
  width: 34px;
  height: 34px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 50%;
  background: transparent;
  color: var(--st-ink-2);
  cursor: pointer;
  transition:
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    transform var(--st-t-fast) var(--st-ease);
}

.st-theme-icon-btn:hover {
  color: var(--st-ink);
  background: var(--st-bg-soft);
  border-color: var(--st-line);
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
</style>
