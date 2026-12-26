<script setup lang="ts">
import { t } from "@shared/i18n";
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
    </div>
    <div class="st-socket-guide-permission" role="note">
      <span class="st-socket-guide-permission-label">{{ t("挂载权限") }}</span>
      <span class="st-socket-guide-permission-value">{{ t("读写（rw）") }}</span>
      <span class="st-socket-guide-permission-desc">
        {{ t("直连本机 socket 必须使用读写权限；只读（ro）限制不了 Docker API 写入，也不存在只写模式。") }}
      </span>
    </div>
    <template v-if="showNote">
      <p class="st-socket-guide-note">
        <strong>{{ t("DPanel / Portainer 等面板：") }}</strong>{{ t("在「挂载目录」中，宿主机路径和容器内路径都填") }}
        <code class="mono">/var/run/docker.sock</code>{{ t("，权限选择") }}<strong>{{ t("读写") }}</strong>{{ t("。") }}
      </p>
      <p class="st-socket-guide-note">
        <strong>docker run / Compose:</strong><code class="mono">/var/run/docker.sock:/var/run/docker.sock:rw</code>
        {{ t("（省略权限后缀默认也是读写）。") }}
      </p>
      <p class="st-socket-guide-note">
        <strong>{{ t("权限边界：") }}</strong>{{ t("挂载 docker.sock 相当于给容器宿主机 root 权限，请只在可信环境使用。需要降低权限时，可以改用受限的 docker-socket-proxy（") }}<code class="mono">docker-compose.managed.yml</code>{{ t("），通过 API 白名单限制可执行的操作。") }}
      </p>
    </template>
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
.st-socket-guide-permission {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  padding: 7px 9px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 35%, var(--st-line));
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
  font-size: 11px;
  line-height: 1.5;
}
.st-socket-guide-permission-label {
  color: var(--st-ink-3);
  font-weight: 600;
}
.st-socket-guide-permission-value {
  padding: 1px 6px;
  border-radius: 5px;
  background: color-mix(in srgb, var(--st-warn) 18%, transparent);
  color: var(--st-ink);
  font-weight: 700;
}
.st-socket-guide-permission-desc {
  color: var(--st-ink-2);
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
.st-socket-guide-note code {
  color: var(--st-ink);
  font-size: 11px;
  white-space: normal;
  overflow-wrap: anywhere;
  word-break: break-word;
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
