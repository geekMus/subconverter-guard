<script setup lang="ts">
import { t } from "@shared/i18n";
import { CircleDot, Loader2, RotateCcw, Save } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted } from "vue";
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

function handleKeydown(event: KeyboardEvent) {
  if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
  if (event.key.toLowerCase() !== "s") return;
  if (!props.dirty || props.saving || event.defaultPrevented) return;
  event.preventDefault();
  emit("save");
}

onMounted(() => window.addEventListener("keydown", handleKeydown));
onBeforeUnmount(() => window.removeEventListener("keydown", handleKeydown));
</script>

<template>
  <Teleport to="body">
    <Transition name="st-save-float">
      <section
        v-if="dirty"
        class="st-save-bar st-save-bar--dirty st-save-bar--floating"
        :aria-label="t('保存更改')"
      >
        <div class="st-save-status" aria-live="polite">
          <span class="st-save-icon" aria-hidden="true">
            <CircleDot class="h-4 w-4" />
          </span>
          <div class="st-save-copy">
            <p class="st-save-title">{{ title }}</p>
            <p class="st-save-hint">
              <span class="st-save-hint-full">{{ subtitle }}</span>
              <span class="st-save-hint-compact">{{ compactHint || subtitle }}</span>
            </p>
          </div>
        </div>
        <div class="st-save-actions">
          <UiButton :disabled="!dirty || saving" @click="emit('reset')" variant="quiet" size="sm">
            <RotateCcw class="h-3.5 w-3.5" />
            {{ effectiveResetLabel }}
          </UiButton>
          <UiButton :disabled="!dirty || saving" @click="emit('save')" variant="primary" size="sm">
            <Loader2 v-if="saving" class="h-3.5 w-3.5 animate-spin" />
            <Save v-else class="h-3.5 w-3.5" />
            {{ saving ? effectiveSavingLabel : effectiveSaveLabel }}
          </UiButton>
        </div>
      </section>
    </Transition>
  </Teleport>
</template>

<style scoped>
.st-save-bar.st-save-bar--floating {
  position: fixed;
  top: auto;
  right: 20px;
  bottom: 20px;
  z-index: 45;
  width: auto;
  max-width: min(560px, calc(100vw - 40px));
  padding: 10px 14px;
  gap: 14px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 40%, var(--st-line));
  border-left: 3px solid var(--st-warn);
  border-radius: var(--st-r-xl);
  background: color-mix(in srgb, var(--st-bg) 92%, transparent);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  box-shadow: var(--st-shadow-3);
}

@media (max-width: 639px) {
  .st-save-bar.st-save-bar--floating {
    top: auto;
    left: 12px;
    right: 12px;
    bottom: calc(12px + env(safe-area-inset-bottom, 0px));
    max-width: none;
    padding: 10px 12px;
    gap: 8px;
    border-radius: var(--st-r-lg);
  }
}

.st-save-float-enter-active,
.st-save-float-leave-active {
  transition:
    opacity 0.22s var(--st-ease),
    transform 0.22s var(--st-ease);
}

.st-save-float-enter-from,
.st-save-float-leave-to {
  opacity: 0;
  transform: translate3d(0, 14px, 0) scale(0.98);
}

@media (prefers-reduced-motion: reduce) {
  .st-save-float-enter-active,
  .st-save-float-leave-active {
    transition: opacity 0.12s linear;
  }
  .st-save-float-enter-from,
  .st-save-float-leave-to {
    transform: none;
  }
}
</style>
