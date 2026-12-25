<script setup lang="ts">
import "md-editor-v3/lib/style.css";
import { MdEditor } from "md-editor-v3";
import type { ToolbarNames } from "md-editor-v3";
import { locale } from "@shared/i18n";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { resolvedTheme } from "../../theme";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    placeholder?: string;
    maxLength?: number;
    ariaLabel?: string;
  }>(),
  { placeholder: "", maxLength: undefined, ariaLabel: "" },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
}>();

const FULL_TOOLBARS: ToolbarNames[] = [
  "bold",
  "italic",
  "strikeThrough",
  "title",
  "quote",
  "unorderedList",
  "orderedList",
  "codeRow",
  "code",
  "link",
  "-",
  "=",
  "preview",
  "catalog",
];
// 移动端点击格式化按钮会让编辑器主动聚焦，可能弹出输入法；只保留不会聚焦的预览入口。
const COMPACT_TOOLBARS: ToolbarNames[] = ["preview", "catalog"];
const COMPACT_QUERY = "(max-width: 639px), (pointer: coarse)";
const compact = ref(false);
let media: MediaQueryList | null = null;

function syncCompact(): void {
  compact.value = typeof window !== "undefined" && window.matchMedia(COMPACT_QUERY).matches;
}

onMounted(() => {
  media = window.matchMedia(COMPACT_QUERY);
  syncCompact();
  media.addEventListener("change", syncCompact);
});

onBeforeUnmount(() => {
  media?.removeEventListener("change", syncCompact);
});

const toolbars = computed(() => (compact.value ? COMPACT_TOOLBARS : FULL_TOOLBARS));

const language = computed(() => (locale.value === "zh" ? "zh-CN" : "en-US"));
const value = computed({
  get: () => props.modelValue,
  set: (next: string) => emit("update:modelValue", next),
});
</script>

<template>
  <div class="st-md-editor" :aria-label="ariaLabel || undefined">
    <MdEditor
      v-model="value"
      :language="language"
      :theme="resolvedTheme"
      :toolbars="toolbars"
      :footers="['markdownTotal', '=']"
      :placeholder="placeholder"
      :max-length="maxLength"
      :auto-focus="false"
      :preview="true"
      :html-preview="false"
      :no-mermaid="true"
      :no-katex="true"
      :no-highlight="true"
      :no-echarts="true"
      :no-prettier="true"
      :no-upload-img="true"
      :show-toolbar-name="false"
    />
  </div>
</template>

<style scoped>
.st-md-editor {
  height: 340px;
  min-height: 240px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg);
}

.st-md-editor :deep(.md-editor) {
  --md-color: var(--st-ink-2);
  --md-hover-color: var(--st-ink);
  --md-bk-color: var(--st-bg);
  --md-bk-color-outstand: var(--st-soft);
  --md-bk-hover-color: var(--st-soft);
  --md-border-color: var(--st-line);
  --md-border-hover-color: var(--st-brand);
  --md-border-active-color: var(--st-brand);
  height: 100%;
  border: 0;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-family: inherit;
  font-size: 12.5px;
}

.st-md-editor :deep(.md-editor-toolbar-wrapper) {
  background: var(--st-soft);
  border-bottom: 1px solid var(--st-line);
}

.st-md-editor :deep(.md-editor-dropdown-overlay) {
  margin-block-start: var(--st-popup-offset, 8px);
}

.st-md-editor :deep(.md-editor-footer) {
  border-top: 1px solid var(--st-line);
  font-size: 11px;
}

.st-md-editor :deep(.md-editor-content) {
  font-size: 12.5px;
  line-height: 1.7;
}

.st-md-editor :deep(.cm-editor) {
  font-family: var(--st-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 12.5px;
  background: transparent;
}

.st-md-editor :deep(.cm-editor.cm-focused) {
  outline: none;
}

.st-md-editor :deep(.md-editor-preview-wrapper) {
  background: var(--st-bg);
}

.st-md-editor :deep(.md-editor-preview) {
  font-size: 12.5px;
  line-height: 1.7;
}

@media (max-width: 639px) {
  .st-md-editor {
    height: 300px;
  }
}
</style>
