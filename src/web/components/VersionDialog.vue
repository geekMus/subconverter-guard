<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type { VersionCheckResponse } from "@shared/types";
import { Bug, ExternalLink, RefreshCw, Server, Star } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { useStarStatus } from "../composables/useStarStatus";
import { formatTime } from "../format";
import { formatVersionLabel } from "../project";
import StarVerifyDialog from "./StarVerifyDialog.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const REPO_URL = "https://github.com/geekMus/subgate";
const IMAGE_URL = "https://github.com/geekMus/subgate/pkgs/container/subgate";
const IMAGE_NAME = "ghcr.io/geekmus/subgate";

const props = withDefaults(
  defineProps<{
    open: boolean;
    info: VersionCheckResponse | null;
    loading: boolean;
    backendCount?: number;
  }>(),
  { backendCount: 0 },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  refresh: [];
  openStarSettings: [];
  openNetwork: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { starStatus, loadStarStatus } = useStarStatus();
const verifyOpen = ref(false);

const currentLabel = computed(() => formatVersionLabel(props.info?.current ?? ""));
const latestLabel = computed(() => (props.info?.latest ? formatVersionLabel(props.info.latest) : ""));
const status = computed(() => {
  if (props.loading && !props.info) return { label: t("检查中"), className: "", dot: false };
  if (!props.info) return { label: t("尚未检查"), className: "", dot: false };
  if (props.info.error) return { label: t("检查失败"), className: "st-pill--warn", dot: true };
  if (props.info.updateAvailable) return { label: t("发现新版本"), className: "st-pill--accent", dot: true };
  return { label: t("已是最新"), className: "st-pill--ok", dot: true };
});

const starSession = computed(() => starStatus.value?.session ?? null);
const starVerified = computed(() => {
  const session = starSession.value;
  return Boolean(session && (session.starred || session.ownerExempt));
});
const starStateLabel = computed(() => {
  const session = starSession.value;
  if (!session) return t("未验证");
  if (session.ownerExempt || session.starred) return t("已 Star");
  return t("尚未 Star");
});
const starStateClass = computed(() => {
  const session = starSession.value;
  if (!session) return "";
  if (session.ownerExempt || session.starred) return "st-pill--ok";
  return "st-pill--warn";
});

const repoUrl = computed(() => props.info?.repoUrl || REPO_URL);
const repoSlug = computed(() => starStatus.value?.repo || "geekMus/subgate");
const repoStarUrl = computed(() => `https://github.com/${repoSlug.value}`);
const imageUrl = computed(() => props.info?.imageUrl || IMAGE_URL);
const imageName = computed(() => props.info?.image || IMAGE_NAME);

// 一键生成脱敏问题反馈链接：仅携带版本、构建与统计信息，严禁包含任何订阅链接、Token、域名或密码。
const reportIssueUrl = computed(() => {
  const lines = [
    "### Environment (redacted)",
    `- Version: ${currentLabel.value || "unknown"}`,
    `- Commit: ${props.info?.commit || "unknown"} (${props.info?.branch || "unknown"})`,
    `- Platform: ${props.info?.os || "unknown"}/${props.info?.arch || "unknown"}`,
    `- Backends configured: ${props.backendCount}`,
    `- Locale: ${locale.value}`,
    `- GitHub Star verified: ${starVerified.value ? "yes" : "no"}`,
    "",
    "### Description",
    "<!-- Please describe the issue and steps to reproduce -->",
  ];
  const params = new URLSearchParams({
    title: `[Bug] ${currentLabel.value || "Subgate"}: `,
    body: lines.join("\n"),
  });
  return `${repoUrl.value.replace(/\/$/, "")}/issues/new?${params.toString()}`;
});

function handleVerified() {
  void loadStarStatus();
}

function handleOpenNetwork() {
  verifyOpen.value = false;
  emit("openNetwork");
}

watch(
  () => props.open,
  (open) => {
    if (open) void loadStarStatus();
  },
  { immediate: true },
);
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('版本信息')"
    :description="t('查看当前版本、检查更新与仓库地址')"
    size="sm"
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

    <div v-if="info?.releaseNotes" class="st-version-notes">
      <div class="st-version-notes-head">
        <span class="st-version-notes-title">
          {{ info.releaseTitle || t("更新说明") }}
        </span>
        <a
          v-if="info.releaseUrl"
          :href="info.releaseUrl"
          target="_blank"
          rel="noopener noreferrer"
          class="st-version-notes-link"
        >
          {{ t("完整说明") }}
          <ExternalLink class="h-3 w-3" />
        </a>
      </div>
      <pre class="st-version-notes-body">{{ info.releaseNotes }}</pre>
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
          <div class="st-version-star-identity">
            <img
              v-if="starSession?.avatarUrl"
              :src="starSession.avatarUrl"
              :alt="starSession.login"
              class="st-version-star-avatar"
              referrerpolicy="no-referrer"
            />
            <span v-if="starSession?.login" class="st-version-star-login">@{{ starSession.login }}</span>
            <span class="st-pill" :class="starStateClass">
              {{ starStateLabel }}
            </span>
          </div>
          <div class="st-version-star-meta">
            <span v-if="starSession?.verifiedAt" class="st-version-star-time">
              {{ t("上次核验：{time}", { time: formatTime(starSession.verifiedAt) }) }}
            </span>
            <a
              v-if="starSession && !starVerified"
              :href="repoStarUrl"
              target="_blank"
              rel="noopener noreferrer"
              class="st-version-star-action"
            >
              {{ t("去点 Star") }}
            </a>
            <button type="button" class="st-version-star-action" @click="verifyOpen = true">
              {{ starVerified ? t("重新验证") : t("验证") }}
            </button>
            <button type="button" class="st-version-star-action" @click="emit('openStarSettings')">
              {{ t("设置") }}
            </button>
          </div>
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
      <a class="st-version-link" :href="repoStarUrl" target="_blank" rel="noopener noreferrer">
        <Star class="h-4 w-4 shrink-0" />
        <span>{{ t("点亮 Star") }}</span>
      </a>
      <a class="st-version-link" :href="reportIssueUrl" target="_blank" rel="noopener noreferrer">
        <Bug class="h-4 w-4 shrink-0" />
        <span>{{ t("脱敏反馈问题") }}</span>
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
    :open="verifyOpen"
    :title="t('GitHub Star 验证')"
    :description="t('使用 GitHub Device Flow 零权限验证')"
    size="sm"
    @update:open="verifyOpen = $event"
  >
    <StarVerifyDialog
      v-if="verifyOpen"
      :repo="repoSlug"
      @verified="handleVerified"
      @close="verifyOpen = false"
      @open-network="handleOpenNetwork"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />
  </UiDialog>
</template>

<style scoped>
.st-version-star {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 5px;
}

.st-version-star-identity {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 6px;
}

.st-version-star-avatar {
  width: 18px;
  height: 18px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  object-fit: cover;
}

.st-version-star-login {
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 11.5px;
  color: var(--st-ink-2);
}

.st-version-star-meta {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 8px;
}

.st-version-star-time {
  font-size: 11px;
  color: var(--st-ink-3);
}

.st-version-star-action {
  border: 0;
  background: none;
  padding: 0;
  font-size: 12px;
  color: var(--st-accent, var(--st-brand-text));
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
.st-version-error,
.st-version-notes {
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
.st-version-notes {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
}
.st-version-notes-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 6px;
}
.st-version-notes-title {
  font-weight: 600;
  color: var(--st-ink);
}
.st-version-notes-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
  color: var(--st-brand-text);
  text-decoration: none;
  white-space: nowrap;
}
.st-version-notes-link:hover {
  text-decoration: underline;
}
.st-version-notes-body {
  margin: 0;
  max-height: 148px;
  overflow-y: auto;
  white-space: pre-wrap;
  word-break: break-word;
  font-family: var(--st-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 11.5px;
  line-height: 1.55;
  color: var(--st-ink-2);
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
@media (max-width: 480px) {
  .st-version-rows > div {
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
  }

  .st-version-rows dd,
  .st-version-star,
  .st-version-star-identity,
  .st-version-star-meta {
    align-items: flex-start;
    justify-content: flex-start;
    text-align: left;
  }

  .st-version-links {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
