<script setup lang="ts">
import { ArrowRight } from "lucide-vue-next";
import { branding } from "../branding";

withDefaults(
  defineProps<{
    compact?: boolean;
    showNote?: boolean;
    embedded?: boolean;
  }>(),
  { compact: false, showNote: true, embedded: false },
);
</script>

<template>
  <div
    class="st-socket-guide"
    :class="{ 'st-socket-guide--compact': compact, 'st-socket-guide--embedded': embedded }"
  >
    <div class="st-socket-guide-flow" role="group" aria-label="Docker socket 挂载对应关系">
      <div class="st-socket-guide-cell">
        <span class="st-socket-guide-label">宿主机文件</span>
        <code class="st-socket-guide-path">/var/run/docker.sock</code>
      </div>
      <span class="st-socket-guide-arrow" aria-hidden="true">
        <ArrowRight class="h-4 w-4" />
      </span>
      <div class="st-socket-guide-cell">
        <span class="st-socket-guide-label">容器内路径</span>
        <code class="st-socket-guide-path">/var/run/docker.sock</code>
      </div>
    </div>
    <p v-if="showNote" class="st-socket-guide-note">
      <strong>DPanel 等面板：</strong>创建 {{ branding.name }} 容器时，在「挂载目录」按左右两列分别填写；不要留空或使用匿名卷。
    </p>
  </div>
</template>

<style scoped>
.st-socket-guide {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  margin-top: 8px;
  padding: 10px;
  border: 1px solid var(--st-zone-line, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-zone-soft, var(--st-soft)) 22%, var(--st-bg));
}
.st-socket-guide-flow {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.st-socket-guide-cell {
  min-width: 0;
  padding: 7px 9px;
  border: 1px solid var(--st-zone-line, var(--st-line));
  border-radius: 8px;
  background: var(--st-bg);
}
.st-socket-guide-label {
  display: block;
  color: var(--st-zone-muted, var(--st-ink-3));
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.3;
}
.st-socket-guide-path {
  display: block;
  margin-top: 2px;
  overflow-wrap: anywhere;
  color: var(--st-zone-ink, var(--st-ink));
  font-family: var(--st-font-mono);
  font-size: 11px;
  line-height: 1.4;
}
.st-socket-guide-arrow {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--st-zone-color, var(--st-brand));
  opacity: 0.7;
}
.st-socket-guide-note {
  margin: 0;
  color: var(--st-zone-muted, var(--st-ink-3));
  font-size: 11px;
  line-height: 1.55;
}
.st-socket-guide-note strong {
  color: var(--st-zone-ink, var(--st-ink-2));
  font-weight: 600;
}
.st-socket-guide--compact {
  margin-top: 0;
  padding: 8px;
}
.st-socket-guide--compact .st-socket-guide-cell {
  padding: 5px 8px;
}
.st-socket-guide--embedded {
  margin-top: 8px;
  padding: 0;
  border: 0;
  background: transparent;
}
.st-socket-guide--embedded .st-socket-guide-note {
  padding: 0 2px;
}
@media (max-width: 639px) {
  .st-socket-guide-flow {
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .st-socket-guide-arrow {
    justify-self: center;
    transform: rotate(90deg);
  }
}
</style>
