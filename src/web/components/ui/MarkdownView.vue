<script setup lang="ts">
import { renderMarkdown } from "@shared/markdown";
import { computed } from "vue";

const props = withDefaults(
  defineProps<{
    content: string;
    emptyText?: string;
  }>(),
  { emptyText: "" },
);

const html = computed(() => renderMarkdown(props.content));
</script>

<template>
  <div v-if="html" class="st-md" v-html="html" />
  <p v-else-if="emptyText" class="st-md-empty">{{ emptyText }}</p>
</template>

<style scoped>
.st-md {
  --md-link: var(--st-brand, var(--pub-accent-strong, currentColor));
  --md-line: color-mix(in srgb, currentColor 18%, transparent);
  --md-code-bg: color-mix(in srgb, currentColor 8%, transparent);
  font-size: inherit;
  line-height: 1.65;
  color: inherit;
  overflow-wrap: anywhere;
}

.st-md :deep(> :first-child) {
  margin-top: 0;
}

.st-md :deep(> :last-child) {
  margin-bottom: 0;
}

.st-md :deep(p) {
  margin: 0 0 6px;
}

.st-md :deep(h1),
.st-md :deep(h2),
.st-md :deep(h3),
.st-md :deep(h4),
.st-md :deep(h5),
.st-md :deep(h6) {
  margin: 10px 0 4px;
  font-weight: 650;
  line-height: 1.4;
  color: var(--st-ink, inherit);
}

.st-md :deep(h1) {
  font-size: 1.14em;
}

.st-md :deep(h2) {
  font-size: 1.08em;
}

.st-md :deep(h3),
.st-md :deep(h4),
.st-md :deep(h5),
.st-md :deep(h6) {
  font-size: 1em;
}

.st-md :deep(strong) {
  font-weight: 650;
}

.st-md :deep(a) {
  color: var(--md-link);
  text-decoration: underline;
  text-underline-offset: 2px;
  word-break: break-all;
}

.st-md :deep(ul),
.st-md :deep(ol) {
  margin: 4px 0 6px;
  padding-left: 1.4em;
}

.st-md :deep(li) {
  margin: 2px 0;
}

.st-md :deep(li > p) {
  margin: 0;
}

.st-md :deep(blockquote) {
  margin: 6px 0;
  padding: 2px 0 2px 10px;
  border-left: 2px solid var(--md-line);
  color: inherit;
  opacity: 0.92;
}

.st-md :deep(code) {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--md-code-bg);
  font-family: var(--st-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 0.92em;
}

.st-md :deep(pre) {
  margin: 6px 0;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--md-code-bg);
  overflow-x: auto;
}

.st-md :deep(pre code) {
  padding: 0;
  background: transparent;
  font-size: 0.92em;
}

.st-md :deep(hr) {
  margin: 8px 0;
  border: 0;
  border-top: 1px solid var(--md-line);
}

.st-md :deep(img) {
  max-width: 100%;
  height: auto;
  border-radius: 8px;
}

.st-md :deep(table) {
  display: block;
  width: 100%;
  margin: 6px 0;
  border-collapse: collapse;
  overflow-x: auto;
  font-size: 0.95em;
}

.st-md :deep(th),
.st-md :deep(td) {
  padding: 4px 8px;
  border: 1px solid var(--md-line);
  text-align: left;
}

.st-md :deep(th) {
  background: var(--md-code-bg);
  font-weight: 600;
}

.st-md :deep(del) {
  opacity: 0.75;
}

.st-md-empty {
  margin: 0;
  font-size: 12px;
  color: var(--st-ink-3);
}
</style>
