<script setup lang="ts">
import { CheckCircle2, CircleDot, Loader2, RotateCcw, Save } from "lucide-vue-next";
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
    cleanText: "所有更改已保存",
    hint: "修改后点击右侧按钮保存才会生效",
    compactHint: "",
    saveLabel: "保存更改",
    savingLabel: "保存中...",
    resetLabel: "放弃更改",
  },
);

const emit = defineEmits<{
  save: [];
  reset: [];
}>();

const title = computed(() => {
  if (!props.dirty) return props.cleanText;
  if (props.dirtyCount > 0) return `有 ${props.dirtyCount} 项未保存更改`;
  return "有未保存更改";
});

const subtitle = computed(() => {
  if (props.dirty) return props.hint;
  if (props.savedAt) return `上次保存 ${props.savedAt}`;
  return props.hint;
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
  <section
    class="st-save-bar"
    :class="{ 'st-save-bar--dirty': dirty }"
    aria-label="保存更改"
  >
    <div class="st-save-status" aria-live="polite">
      <span class="st-save-icon" aria-hidden="true">
        <CircleDot v-if="dirty" class="h-4 w-4" />
        <CheckCircle2 v-else class="h-4 w-4" />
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
        {{ resetLabel }}
      </UiButton>
      <UiButton :disabled="!dirty || saving" @click="emit('save')" variant="primary" size="sm">
        <Loader2 v-if="saving" class="h-3.5 w-3.5 animate-spin" />
        <Save v-else class="h-3.5 w-3.5" />
        {{ saving ? savingLabel : saveLabel }}
      </UiButton>
    </div>
  </section>
</template>
