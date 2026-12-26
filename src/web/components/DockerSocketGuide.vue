<script setup lang="ts">
import { t } from "@shared/i18n";
import { ArrowRight, Check, Copy } from "lucide-vue-next";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";

withDefaults(
  defineProps<{
    compact?: boolean;
    showNote?: boolean;
    embedded?: boolean;
  }>(),
  { compact: false, showNote: true, embedded: false },
);

const MOUNT_SNIPPET = "/var/run/docker.sock:/var/run/docker.sock:rw";
const COPY_KEY = "docker-socket-mount-snippet";
const { isCopied, markCopied } = useCopyFeedback();

async function copySnippet() {
  try {
    await copyToClipboard(MOUNT_SNIPPET);
    markCopied(COPY_KEY);
  } catch {
    // ignore clipboard error
  }
}
</script>

<template>
  <div
    class="st-socket-guide"
    :class="{ 'st-socket-guide--compact': compact, 'st-socket-guide--embedded': embedded }"
  >
    <div class="st-socket-guide-flow" role="group" :aria-label="t('Docker socket 挂载对应关系')">
      <div class="st-socket-guide-cell">
        <span class="st-socket-guide-label">{{ t("宿主机文件") }}</span>
        <code class="st-socket-guide-path">/var/run/docker.sock</code>
      </div>
      <span class="st-socket-guide-arrow" aria-hidden="true">
        <ArrowRight class="h-4 w-4" />
      </span>
      <div class="st-socket-guide-cell">
        <span class="st-socket-guide-label">{{ t("容器内路径") }}</span>
        <code class="st-socket-guide-path">/var/run/docker.sock</code>
      </div>
      <el-tag class="st-pill st-pill--warn st-socket-guide-rw">{{ t("读写 (rw)") }}</el-tag>
    </div>

    <div class="st-socket-guide-snippet">
      <code class="mono min-w-0 flex-1 break-all text-[11.5px] text-ink">{{ MOUNT_SNIPPET }}</code>
      <button
        type="button"
        class="st-socket-guide-copy"
        :class="{ 'is-copied': isCopied(COPY_KEY) }"
        :title="isCopied(COPY_KEY) ? t('已复制') : t('复制')"
        :aria-label="isCopied(COPY_KEY) ? t('已复制') : t('复制')"
        @click="copySnippet"
      >
        <Check v-if="isCopied(COPY_KEY)" class="h-3.5 w-3.5" />
        <Copy v-else class="h-3.5 w-3.5" />
        <span>{{ isCopied(COPY_KEY) ? t("已复制") : t("复制") }}</span>
      </button>
    </div>

    <p v-if="showNote" class="st-socket-guide-note">
      {{ t("面板挂载请选「读写」；需收敛权限时改用 docker-socket-proxy（") }}<code class="mono">docker-compose.managed.yml</code>{{ t("）。") }}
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
  background: color-mix(in srgb, var(--st-zone-soft, var(--st-bg-soft)) 22%, var(--st-bg));
}
.st-socket-guide-flow {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr) auto;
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
  font-size: 11px;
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
.st-socket-guide-rw {
  justify-self: end;
  white-space: nowrap;
}
.st-socket-guide-snippet {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px 6px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
}
.st-socket-guide-copy {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 550;
  cursor: pointer;
  transition:
    color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-socket-guide-copy:hover {
    border-color: var(--st-line-2);
    color: var(--st-ink);
  }
}
.st-socket-guide-copy.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-socket-guide-note {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}
.st-socket-guide-note code {
  color: var(--st-ink-2);
  font-size: 11px;
  overflow-wrap: anywhere;
}
.st-socket-guide--compact {
  margin-top: 0;
  padding: 10px;
}
.st-socket-guide--compact .st-socket-guide-cell {
  padding: 6px 8px;
}
.st-socket-guide--embedded {
  margin-top: 0;
  padding: 0;
  border: 0;
  background: transparent;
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
  .st-socket-guide-rw {
    justify-self: start;
  }
  .st-socket-guide-copy {
    height: 32px;
  }
}
</style>
