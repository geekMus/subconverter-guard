<script setup lang="ts">
import { t } from "@shared/i18n";
import { ElInput } from "element-plus/es/components/input/index";
import { computed, onBeforeUnmount, ref } from "vue";

defineOptions({ inheritAttrs: false });

const props = withDefaults(
  defineProps<{
    modelValue?: string;
    rows?: number;
    resizeLabel?: string;
  }>(),
  {
    modelValue: "",
    rows: 1,
    resizeLabel: "",
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
}>();

const rootRef = ref<HTMLElement | null>(null);
const resizeLabelText = computed(() => props.resizeLabel || t("拖拽调整输入框高度"));
const inputRef = ref<InstanceType<typeof ElInput> | null>(null);
const resizing = ref(false);

let activePointerId: number | null = null;
let startY = 0;
let startHeight = 0;
let minHeight = 40;

function getTextarea(): HTMLTextAreaElement | null {
  return rootRef.value?.querySelector<HTMLTextAreaElement>("textarea") ?? null;
}

function focus() {
  inputRef.value?.focus();
}

function onPointerMove(event: PointerEvent) {
  if (!resizing.value || event.pointerId !== activePointerId) return;
  const textarea = getTextarea();
  if (!textarea) return;
  const maxHeight = Math.max(520, Math.round(window.innerHeight * 0.72));
  const nextHeight = Math.min(
    maxHeight,
    Math.max(minHeight, Math.round(startHeight + event.clientY - startY)),
  );
  textarea.style.height = nextHeight + "px";
}

function stopResize(event?: PointerEvent) {
  if (event && activePointerId !== null && event.pointerId !== activePointerId) return;
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerup", stopResize);
  window.removeEventListener("pointercancel", stopResize);
  activePointerId = null;
  resizing.value = false;
  document.documentElement.classList.remove("pub-textarea-resizing");
}

function startResize(event: PointerEvent) {
  if (event.button !== 0) return;
  const textarea = getTextarea();
  if (!textarea) return;
  event.preventDefault();
  event.stopPropagation();
  const computedMin = Number.parseFloat(window.getComputedStyle(textarea).minHeight);
  minHeight = Number.isFinite(computedMin) && computedMin > 0 ? Math.round(computedMin) : 40;
  activePointerId = event.pointerId;
  startY = event.clientY;
  startHeight = textarea.getBoundingClientRect().height;
  resizing.value = true;
  document.documentElement.classList.add("pub-textarea-resizing");
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", stopResize);
  window.addEventListener("pointercancel", stopResize);
}

function handleUpdate(value: string | number | undefined) {
  emit("update:modelValue", value === undefined || value === null ? "" : String(value));
}

onBeforeUnmount(() => {
  stopResize();
});

defineExpose({ focus });
</script>

<template>
  <div ref="rootRef" class="pub-textarea" :class="{ 'is-resizing': resizing }">
    <ElInput
      ref="inputRef"
      v-bind="$attrs"
      :model-value="props.modelValue"
      type="textarea"
      :rows="props.rows"
      resize="none"
      @update:model-value="handleUpdate"
    />
    <button
      type="button"
      class="pub-resize-handle"
      tabindex="-1"
      :aria-label="resizeLabelText"
      :title="resizeLabelText"
      @pointerdown="startResize"
    >
      <svg viewBox="0 0 14 16" fill="none" aria-hidden="true">
        <path
          d="M7 2.5 4.5 5M7 2.5 9.5 5M7 13.5l-2.5-2.5M7 13.5l2.5-2.5"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
    </button>
  </div>
</template>
