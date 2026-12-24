<script setup lang="ts">
import { t } from "@shared/i18n";
import { computed } from "vue";

type ReasonPart =
  | { kind: "text"; text: string }
  | { kind: "log"; text: string; id: number }
  | { kind: "subscription"; text: string; id: string };

const props = defineProps<{
  reason: string;
}>();

const emit = defineEmits<{
  openLog: [id: number];
  openSubscription: [id: string];
}>();

const REF_PATTERN = /(来自日志|From log)\s*#(\d+)|(来自订阅统计|From subscription insights)\s+([^\s]+)/gi;

const parts = computed<ReasonPart[]>(() => {
  const text = props.reason ?? "";
  const result: ReasonPart[] = [];
  let lastIndex = 0;
  REF_PATTERN.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = REF_PATTERN.exec(text)) !== null) {
    if (match.index > lastIndex) {
      result.push({ kind: "text", text: text.slice(lastIndex, match.index) });
    }
    const raw = match[0];
    if (match[2] !== undefined) {
      const idText = `#${match[2]}`;
      const prefix = raw.slice(0, raw.length - idText.length);
      if (prefix) result.push({ kind: "text", text: prefix });
      result.push({ kind: "log", text: idText, id: Number(match[2]) });
    } else {
      const id = match[4] ?? "";
      const prefix = raw.slice(0, raw.length - id.length);
      if (prefix) result.push({ kind: "text", text: prefix });
      result.push({ kind: "subscription", text: id, id });
    }
    lastIndex = match.index + raw.length;
  }
  if (lastIndex < text.length) {
    result.push({ kind: "text", text: text.slice(lastIndex) });
  }
  return result;
});
</script>

<template>
  <template v-for="(part, index) in parts" :key="index">
    <button
      v-if="part.kind === 'log'"
      type="button"
      class="st-ref-link"
      :title="t('查看请求日志 {id}', { id: part.text })"
      @click.stop="emit('openLog', part.id)"
    >{{ part.text }}</button>
    <button
      v-else-if="part.kind === 'subscription'"
      type="button"
      class="st-ref-link"
      :title="t('查看订阅详情')"
      @click.stop="emit('openSubscription', part.id)"
    >{{ part.text }}</button>
    <template v-else>{{ part.text }}</template>
  </template>
</template>
