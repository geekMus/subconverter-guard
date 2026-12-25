<script setup lang="ts">
import { t } from "@shared/i18n";
import type { StarGateStatus, VersionCheckResponse } from "@shared/types";
import { ExternalLink, RefreshCw, Server } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import { formatVersionLabel } from "../project";
import UiButton from "./ui/UiButton.vue";
import StarVerifyDialog from "./StarVerifyDialog.vue";
import UiDialog from "./ui/UiDialog.vue";

const REPO_URL = "https://github.com/geekMus/subgate";
const IMAGE_URL = "https://github.com/geekMus/subgate/pkgs/container/subgate";
const IMAGE_NAME = "ghcr.io/geekmus/subgate";

const props = defineProps<{
  open: boolean;
  info: VersionCheckResponse | null;
  loading: boolean;
}>();

const emit = defineEmits<{
  "update:open": [open: boolean];
  refresh: [];
}>();

const currentLabel = computed(() => formatVersionLabel(props.info?.current ?? ""));
const latestLabel = computed(() => (props.info?.latest ? formatVersionLabel(props.info.latest) : ""));
const status = computed(() => {
  if (props.loading && !props.info) return { label: t("检查中"), className: "", dot: false };
  if (!props.info) return { label: t("尚未检查"), className: "", dot: false };
  if (props.info.error) return { label: t("检查失败"), className: "st-pill--warn", dot: true };
  if (props.info.updateAvailable) return { label: t("发现新版本"), className: "st-pill--accent", dot: true };
  return { label: t("已是最新"), className: "st-pill--ok", dot: true };
});
const star = ref<StarGateStatus | null>(null);
const verifyOpen = ref(false);
const isDesktop = ref(false);
let media: MediaQueryList | undefined;

function syncViewport(event?: MediaQueryListEvent) {
  isDesktop.value = event ? event.matches : Boolean(media?.matches);
}

onMounted(() => {
  media = window.matchMedia("(min-width: 640px)");
  syncViewport();
  media.addEventListener("change", syncViewport);
});

onBeforeUnmount(() => media?.removeEventListener("change", syncViewport));
const starVerified = computed(() => {
  const session = star.value?.session;
  return Boolean(session && (session.starred || session.ownerExempt));
});

async function loadStar() {
  try {
    star.value = await api.starStatus();
  } catch {
    star.value = null;
  }
}

watch(
  () => props.open,
  (open) => {
    if (open) void loadStar();
  },
  { immediate: true },
);

const repoUrl = computed(() => props.info?.repoUrl || REPO_URL);
const imageUrl = computed(() => props.info?.imageUrl || IMAGE_URL);
const imageName = computed(() => props.info?.image || IMAGE_NAME);
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('版本信息')"
    :description="t('查看当前版本、检查更新与仓库地址')"
    :size="isDesktop ? 'md' : 'sm'"
    @update:open="emit('update:open', $event)"
  >
    <div class="st-version-hero">
      <div class="min-w-0">
        <span class="st-version-hero-label">{{ t("当前版本") }}</span>
        <span class="st-version-hero-value mono">{{ currentLabel || "—" }}</span>
      </div>
      <el-tag
        class="st-pill shrink-0"
        :class="[status.className, { 'st-pill--dot': status.dot }]"
      >
        {{ status.label }}
      </el-tag>
    </div>

    <div v-if="info?.updateAvailable" class="st-version-update">
      <p class="st-version-update-title">
        {{ t("发现新版本") }} <span class="mono">{{ latestLabel }}</span>
      </p>
      <p class="st-version-update-text">
        {{ t("当前版本落后于最新发布版本，可以拉取 {image} 的最新镜像并重建容器。", { image: imageName }) }}
      </p>
    </div>
    <div v-else-if="info?.error" class="st-version-error">
      {{ t("无法检查更新：{error}", { error: info.error }) }}
    </div>

    <dl class="st-version-rows">
      <div>
        <dt>{{ t("最新版本") }}</dt>
        <dd class="mono">{{ latestLabel || (loading ? t("检查中...") : "—") }}</dd>
      </div>
      <div>
        <dt>{{ t("镜像地址") }}</dt>
        <dd class="mono">{{ imageName }}</dd>
      </div>
      <div>
        <dt>{{ t("GitHub Star") }}</dt>
        <dd class="st-version-star">
          <span class="st-pill" :class="starVerified ? 'st-pill--ok' : ''">
            {{ starVerified ? t("已验证") : t("未验证") }}
          </span>
          <el-popover
            v-if="!isDesktop"
            v-model:visible="verifyOpen"
            placement="top"
            :width="320"
            trigger="click"
            popper-class="st-star-popover"
          >
            <template #reference>
              <button type="button" class="st-version-star-action">
                {{ starVerified ? t("重新验证") : t("验证") }}
              </button>
            </template>
            <StarVerifyDialog v-if="verifyOpen" @verified="loadStar" @close="verifyOpen = false" />
          </el-popover>
          <button
            v-else
            type="button"
            class="st-version-star-action"
            @click="verifyOpen = true"
          >
            {{ starVerified ? t("重新验证") : t("验证") }}
          </button>
        </dd>
      </div>
      <div>
        <dt>{{ t("上次检查") }}</dt>
        <dd>{{ info?.checkedAt ? formatTime(info.checkedAt) : t("尚未检查") }}</dd>
      </div>
    </dl>

    <div class="st-version-links">
      <a class="st-version-link" :href="repoUrl" target="_blank" rel="noopener noreferrer">
        <ExternalLink class="h-4 w-4 shrink-0" />
        <span>{{ t("GitHub 仓库") }}</span>
      </a>
      <a class="st-version-link" :href="imageUrl" target="_blank" rel="noopener noreferrer">
        <Server class="h-4 w-4 shrink-0" />
        <span>{{ t("镜像仓库") }}</span>
      </a>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
      <UiButton variant="primary" size="sm" :loading="loading" @click="emit('refresh')">
        <RefreshCw v-if="!loading" class="h-3.5 w-3.5" />
        {{ t("检查更新") }}
      </UiButton>
    </template>
  </UiDialog>
  <UiDialog
    v-if="isDesktop"
    v-model:open="verifyOpen"
    :title="t('GitHub Star 验证')"
    size="md"
  >
    <StarVerifyDialog v-if="verifyOpen" @verified="loadStar" @close="verifyOpen = false" />
  </UiDialog>
</template>

<style scoped>
.st-version-star {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.st-version-star-action {
  border: 0;
  background: none;
  padding: 0;
  font-size: 12.5px;
  color: var(--st-accent, var(--st-text));
  cursor: pointer;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.st-version-hero {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 11px;
  background: var(--st-bg-soft);
}
.st-version-hero-label {
  display: block;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}
.st-version-hero-value {
  display: block;
  margin-top: 2px;
  color: var(--st-ink);
  font-size: 15px;
  font-weight: 600;
  line-height: 1.35;
  word-break: break-all;
}
.st-version-update,
.st-version-error {
  margin-top: 10px;
  padding: 10px 12px;
  border: 1px solid transparent;
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.55;
}
.st-version-update {
  border-color: color-mix(in srgb, var(--st-brand) 32%, var(--st-line));
  background: var(--st-brand-soft);
  color: var(--st-ink-2);
}
.st-version-update-title {
  margin: 0;
  color: var(--st-brand-text);
  font-weight: 600;
}
.st-version-update-text {
  margin: 3px 0 0;
  color: var(--st-ink-2);
}
.st-version-error {
  border-color: color-mix(in srgb, var(--st-warn) 35%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-version-rows {
  margin: 12px 0 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 11px;
}
.st-version-rows > div {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 9px 12px;
  border-bottom: 1px solid var(--st-line);
  font-size: 12px;
  line-height: 1.5;
}
.st-version-rows > div:last-child {
  border-bottom: 0;
}
.st-version-rows dt {
  flex: none;
  color: var(--st-ink-3);
}
.st-version-rows dd {
  min-width: 0;
  margin: 0;
  color: var(--st-ink-2);
  text-align: right;
  word-break: break-all;
}
.st-version-links {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
  margin-top: 10px;
}
.st-version-link {
  display: flex;
  align-items: center;
  gap: 7px;
  min-height: 40px;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  text-decoration: none;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
.st-version-link:focus-visible {
  border-color: color-mix(in srgb, var(--st-brand) 42%, var(--st-line));
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
@media (hover: hover) and (pointer: fine) {
  .st-version-link:hover {
    border-color: color-mix(in srgb, var(--st-brand) 42%, var(--st-line));
    background: var(--st-bg-soft);
    color: var(--st-ink);
  }
}
.st-version-link span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
@media (max-width: 420px) {
  .st-version-links {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
