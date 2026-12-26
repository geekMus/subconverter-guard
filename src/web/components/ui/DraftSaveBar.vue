<script setup lang="ts">
import { t } from "@shared/i18n";
import { ChevronUp, GripHorizontal, Loader2, RotateCcw, Save, X } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import UiButton from "./UiButton.vue";

const props = withDefaults(
  defineProps<{
    dirty: boolean;
    saving?: boolean;
    dirtyCount?: number;
    savedAt?: string;
    cleanText?: string;
    hint?: string;
    compactHint?: string;
    saveLabel?: string;
    savingLabel?: string;
    resetLabel?: string;
  }>(),
  {
    saving: false,
    dirtyCount: 0,
    savedAt: "",
    cleanText: "",
    hint: "",
    compactHint: "",
    saveLabel: "",
    savingLabel: "",
    resetLabel: "",
  },
);

const emit = defineEmits<{
  save: [];
  reset: [];
}>();

const STORAGE_KEY = "subgate_save_dock_pos_v1";
const EDGE_MARGIN = 12;
const DRAG_THRESHOLD_PX = 5;

const dockRef = ref<HTMLElement | null>(null);
const expanded = ref(false);
const isDragging = ref(false);

const posRight = ref(20);
const posBottom = ref(20);
const viewportW = ref(typeof window !== "undefined" ? window.innerWidth : 1280);
const viewportH = ref(typeof window !== "undefined" ? window.innerHeight : 800);
const dockWidth = ref(128);

let activePointerId: number | null = null;
let startClientX = 0;
let startClientY = 0;
let startRight = 20;
let startBottom = 20;
let movedDuringDrag = false;
let suppressClickUntil = 0;
let prevUserSelect = "";

const effectiveCleanText = computed(() => props.cleanText || t("所有更改已保存"));
const effectiveHint = computed(() => props.hint || t("修改后点击「保存更改」才会生效"));
const effectiveSaveLabel = computed(() => props.saveLabel || t("保存更改"));
const effectiveSavingLabel = computed(() => props.savingLabel || t("保存中…"));
const effectiveResetLabel = computed(() => props.resetLabel || t("放弃更改"));

const title = computed(() => {
  if (!props.dirty) return effectiveCleanText.value;
  if (props.dirtyCount > 0) return t("{count} 项修改未保存", { count: props.dirtyCount });
  return t("有未保存的修改");
});

const subtitle = computed(() => {
  if (props.dirty) return effectiveHint.value;
  if (props.savedAt) return t("上次保存 {time}", { time: props.savedAt });
  return effectiveHint.value;
});

const expandDown = computed(() => posBottom.value > viewportH.value * 0.55);
const alignLeft = computed(() => posRight.value > viewportW.value * 0.55);

const dockStyle = computed(() => ({
  right: `${Math.round(posRight.value)}px`,
  bottom: `calc(${Math.round(posBottom.value)}px + env(safe-area-inset-bottom, 0px))`,
}));

const cardStyle = computed(() => {
  const vw = viewportW.value || 1280;
  const cardW = Math.min(296, vw - EDGE_MARGIN * 2);
  const pillRightX = vw - posRight.value;
  const pillLeftX = pillRightX - dockWidth.value;
  const idealLeft = alignLeft.value ? pillLeftX : pillRightX - cardW;
  const maxLeft = Math.max(EDGE_MARGIN, vw - EDGE_MARGIN - cardW);
  const clampedLeft = Math.min(Math.max(idealLeft, EDGE_MARGIN), maxLeft);
  return {
    width: `${Math.round(cardW)}px`,
    left: `${Math.round(clampedLeft - pillLeftX)}px`,
    right: "auto",
  };
});

function clampPosition(nextRight: number, nextBottom: number) {
  const vw = window.innerWidth || 1280;
  const vh = window.innerHeight || 800;
  viewportW.value = vw;
  viewportH.value = vh;
  const rect = dockRef.value?.getBoundingClientRect();
  const pillW = rect?.width || dockWidth.value || 128;
  const pillH = rect?.height || 44;
  dockWidth.value = pillW;
  const maxRight = Math.max(EDGE_MARGIN, vw - pillW - EDGE_MARGIN);
  const maxBottom = Math.max(EDGE_MARGIN, vh - pillH - EDGE_MARGIN);
  posRight.value = Math.min(Math.max(nextRight, EDGE_MARGIN), maxRight);
  posBottom.value = Math.min(Math.max(nextBottom, EDGE_MARGIN), maxBottom);
}

function loadSavedPosition() {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw) as { right?: unknown; bottom?: unknown };
    if (typeof parsed.right === "number" && Number.isFinite(parsed.right)) {
      posRight.value = parsed.right;
    }
    if (typeof parsed.bottom === "number" && Number.isFinite(parsed.bottom)) {
      posBottom.value = parsed.bottom;
    }
  } catch {
    // ignore storage errors
  }
}

function persistPosition() {
  try {
    window.localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ right: Math.round(posRight.value), bottom: Math.round(posBottom.value) }),
    );
  } catch {
    // ignore storage errors
  }
}

function onPointerMove(event: PointerEvent) {
  if (activePointerId !== null && event.pointerId !== activePointerId) return;
  const dx = event.clientX - startClientX;
  const dy = event.clientY - startClientY;
  if (!movedDuringDrag && Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;
  if (!movedDuringDrag) {
    movedDuringDrag = true;
    isDragging.value = true;
    prevUserSelect = document.body.style.userSelect;
    document.body.style.userSelect = "none";
  }
  event.preventDefault();
  clampPosition(startRight - dx, startBottom - dy);
}

function stopDrag(commitPersist: boolean) {
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerup", onPointerUp);
  window.removeEventListener("pointercancel", onPointerCancel);
  if (movedDuringDrag) {
    document.body.style.userSelect = prevUserSelect;
    suppressClickUntil = performance.now() + 120;
    if (commitPersist) persistPosition();
  }
  activePointerId = null;
  movedDuringDrag = false;
  isDragging.value = false;
}

function onPointerUp(event: PointerEvent) {
  if (activePointerId !== null && event.pointerId !== activePointerId) return;
  stopDrag(true);
}

function onPointerCancel(event: PointerEvent) {
  if (activePointerId !== null && event.pointerId !== activePointerId) return;
  stopDrag(false);
}

function onDragPointerDown(event: PointerEvent) {
  if (event.pointerType === "mouse" && event.button !== 0) return;
  activePointerId = event.pointerId;
  startClientX = event.clientX;
  startClientY = event.clientY;
  startRight = posRight.value;
  startBottom = posBottom.value;
  movedDuringDrag = false;
  window.addEventListener("pointermove", onPointerMove, { passive: false });
  window.addEventListener("pointerup", onPointerUp);
  window.addEventListener("pointercancel", onPointerCancel);
}

function onPillClick() {
  if (performance.now() < suppressClickUntil) return;
  expanded.value = !expanded.value;
}

function handleResize() {
  clampPosition(posRight.value, posBottom.value);
}

function handleKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && expanded.value) {
    expanded.value = false;
    return;
  }
  if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
  if (event.key.toLowerCase() !== "s") return;
  if (!props.dirty || props.saving || event.defaultPrevented) return;
  event.preventDefault();
  emit("save");
}

watch(
  () => props.dirty,
  (isDirty) => {
    if (!isDirty) {
      expanded.value = false;
    } else {
      void nextTick(() => clampPosition(posRight.value, posBottom.value));
    }
  },
);

onMounted(() => {
  loadSavedPosition();
  clampPosition(posRight.value, posBottom.value);
  window.addEventListener("keydown", handleKeydown);
  window.addEventListener("resize", handleResize);
});

onBeforeUnmount(() => {
  stopDrag(false);
  window.removeEventListener("keydown", handleKeydown);
  window.removeEventListener("resize", handleResize);
});
</script>

<template>
  <Teleport to="body">
    <Transition name="st-save-float">
      <div
        v-if="dirty"
        ref="dockRef"
        class="st-save-dock"
        :class="{ 'is-dragging': isDragging, 'is-expanded': expanded }"
        :style="dockStyle"
      >
        <Transition name="st-save-card-pop">
          <section
            v-if="expanded"
            class="st-save-card"
            :class="{ 'is-down': expandDown }"
            :style="cardStyle"
            :aria-label="t('保存更改')"
          >
            <header class="st-save-card-head" @pointerdown="onDragPointerDown">
              <div class="st-save-card-status" aria-live="polite">
                <span class="st-save-dot" aria-hidden="true" />
                <p class="st-save-card-title">{{ title }}</p>
              </div>
              <button
                type="button"
                class="st-save-card-close"
                :title="t('收起')"
                :aria-label="t('收起')"
                @pointerdown.stop
                @click="expanded = false"
              >
                <X class="h-3.5 w-3.5" />
              </button>
            </header>

            <p class="st-save-card-hint">
              <span class="st-save-hint-full">{{ subtitle }}</span>
              <span class="st-save-hint-compact">{{ compactHint || subtitle }}</span>
            </p>

            <div class="st-save-card-actions">
              <UiButton :disabled="!dirty || saving" variant="quiet" size="sm" @click="emit('reset')">
                <RotateCcw class="h-3.5 w-3.5" />
                <span>{{ effectiveResetLabel }}</span>
              </UiButton>
              <UiButton :disabled="!dirty || saving" variant="primary" size="sm" @click="emit('save')">
                <Loader2 v-if="saving" class="h-3.5 w-3.5 animate-spin" />
                <Save v-else class="h-3.5 w-3.5" />
                <span>{{ saving ? effectiveSavingLabel : effectiveSaveLabel }}</span>
              </UiButton>
            </div>
          </section>
        </Transition>

        <button
          type="button"
          class="st-save-pill"
          :class="{ 'is-expanded': expanded, 'is-saving': saving }"
          :aria-expanded="expanded"
          :title="t('点击展开或收起，按住可拖拽位置')"
          :aria-label="title"
          @pointerdown="onDragPointerDown"
          @click="onPillClick"
        >
          <span class="st-save-pill-grip" aria-hidden="true">
            <GripHorizontal class="h-3.5 w-3.5" />
          </span>
          <span class="st-save-pill-icon" aria-hidden="true">
            <Loader2 v-if="saving" class="h-3.5 w-3.5 animate-spin" />
            <Save v-else class="h-3.5 w-3.5" />
            <span v-if="!saving" class="st-save-pill-dot" />
          </span>
          <span class="st-save-pill-label">
            {{ saving ? effectiveSavingLabel : t("未保存") }}
          </span>
          <span v-if="!saving && dirtyCount > 0" class="st-save-pill-count mono">
            {{ dirtyCount > 99 ? "99+" : dirtyCount }}
          </span>
          <ChevronUp class="st-save-pill-caret h-3.5 w-3.5" :class="{ 'is-open': expanded }" aria-hidden="true" />
        </button>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.st-save-dock {
  position: fixed;
  z-index: 45;
  display: inline-flex;
  align-items: center;
  justify-content: flex-end;
  pointer-events: auto;
}

.st-save-pill {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 40px;
  padding: 0 12px 0 9px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 46%, var(--st-line));
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg) 94%, transparent);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  color: var(--st-ink);
  font-family: var(--st-font-body);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1;
  box-shadow: var(--st-shadow-3);
  cursor: grab;
  touch-action: none;
  user-select: none;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease),
    transform var(--st-t-fast) var(--st-ease);
}

.st-save-pill:hover {
  border-color: color-mix(in srgb, var(--st-warn) 65%, var(--st-line));
  background: var(--st-bg);
}

.st-save-dock.is-dragging .st-save-pill,
.st-save-pill:active {
  cursor: grabbing;
}

.st-save-dock.is-dragging .st-save-pill {
  transform: scale(1.03);
}

.st-save-pill.is-expanded {
  border-color: var(--st-brand-line);
  background: var(--st-bg);
}

.st-save-pill:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}

.st-save-pill-grip {
  display: inline-flex;
  align-items: center;
  color: var(--st-ink-3);
  opacity: 0.72;
}

.st-save-pill-icon {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--st-warn);
}

.st-save-pill.is-expanded .st-save-pill-icon {
  color: var(--st-brand-text);
}

.st-save-pill-dot {
  position: absolute;
  top: -2px;
  right: -3px;
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--st-warn);
  box-shadow: 0 0 0 1.5px var(--st-bg);
}

.st-save-pill-label {
  white-space: nowrap;
}

.st-save-pill-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 19px;
  height: 19px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
  font-size: 11px;
  font-weight: 700;
}

.st-save-pill-caret {
  color: var(--st-ink-3);
  transition: transform 0.2s var(--st-ease);
}

.st-save-pill-caret.is-open {
  transform: rotate(180deg);
}

.st-save-card {
  position: absolute;
  bottom: calc(100% + 8px);
  padding: 12px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 38%, var(--st-line));
  border-radius: var(--st-r-xl);
  background: color-mix(in srgb, var(--st-bg) 96%, transparent);
  backdrop-filter: blur(14px);
  -webkit-backdrop-filter: blur(14px);
  box-shadow: var(--st-shadow-3);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-save-card.is-down {
  bottom: auto;
  top: calc(100% + 8px);
}

.st-save-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  cursor: grab;
  touch-action: none;
  user-select: none;
}

.st-save-dock.is-dragging .st-save-card-head {
  cursor: grabbing;
}

.st-save-card-status {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-save-dot {
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 999px;
  background: var(--st-warn);
  box-shadow: 0 0 0 3px var(--st-warn-soft);
}

.st-save-card-title {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
  line-height: 1.35;
}

.st-save-card-close {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 26px;
  height: 26px;
  border: 0;
  border-radius: var(--st-r-sm);
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  transition: background-color var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.st-save-card-close:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-save-card-hint {
  margin: 0;
  font-size: 11.5px;
  color: var(--st-ink-3);
  line-height: 1.45;
}

.st-save-hint-compact {
  display: none;
}

.st-save-card-actions {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.st-save-card-actions :deep(.el-button) {
  width: 100%;
  margin: 0;
}

@media (max-width: 639px) {
  .st-save-pill {
    height: 44px;
    padding: 0 13px 0 10px;
  }
  .st-save-hint-full {
    display: none;
  }
  .st-save-hint-compact {
    display: inline;
  }
}

.st-save-float-enter-active,
.st-save-float-leave-active {
  transition:
    opacity 0.2s var(--st-ease),
    transform 0.2s var(--st-ease);
}

.st-save-float-enter-from,
.st-save-float-leave-to {
  opacity: 0;
  transform: translate3d(0, 12px, 0) scale(0.94);
}

.st-save-card-pop-enter-active,
.st-save-card-pop-leave-active {
  transition:
    opacity 0.18s var(--st-ease),
    transform 0.18s var(--st-ease);
}

.st-save-card-pop-enter-from,
.st-save-card-pop-leave-to {
  opacity: 0;
  transform: translate3d(0, 6px, 0) scale(0.97);
}

.st-save-card.is-down.st-save-card-pop-enter-from,
.st-save-card.is-down.st-save-card-pop-leave-to {
  transform: translate3d(0, -6px, 0) scale(0.97);
}

@media (prefers-reduced-motion: reduce) {
  .st-save-float-enter-active,
  .st-save-float-leave-active,
  .st-save-card-pop-enter-active,
  .st-save-card-pop-leave-active,
  .st-save-pill-caret {
    transition: opacity 0.12s linear;
  }
  .st-save-float-enter-from,
  .st-save-float-leave-to,
  .st-save-card-pop-enter-from,
  .st-save-card-pop-leave-to {
    transform: none;
  }
}
</style>
