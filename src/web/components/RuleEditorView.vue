<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleProfileContent,
  RuleProfileDetail,
  RuleProfileInput,
  RuleProfileLinks,
  RuleProfileStatus,
  RuleProxyGroup,
  RuleProvider,
  RuleValidation,
} from "@shared/types";
import {
  ArrowLeft,
  Check,
  CircleAlert,
  ClipboardCheck,
  Copy,
  Download,
  FileText,
  RefreshCw,
  Rocket,
  Save,
  SquareCode,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import RuleCanvasEditor from "./RuleCanvasEditor.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  profileId: number | null;
  defaultContent: RuleProfileContent | null;
  publicRulesEnabled?: boolean;
}>();

const emit = defineEmits<{
  back: [];
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
}>();

interface EditableGroup {
  name: string;
  kind: string;
  entriesText: string;
  url: string;
  interval: number;
  timeout: number;
  tolerance: number;
}

const { isCopied, markCopied } = useCopyFeedback();

const loading = ref(true);
const saving = ref(false);
const validating = ref(false);
const publishing = ref(false);
const exporting = ref<"" | "json" | "ini" | "yaml" | "list">("");
const validation = ref<RuleValidation | null>(null);
const validatedSnapshot = ref("");
const baseline = ref("");

const editor = reactive({
  id: null as number | null,
  name: "",
  description: "",
  enabled: true,
  listedOnPublicPage: true,
  groups: [] as EditableGroup[],
  providers: [] as RuleProvider[],
  rulesText: "",
  token: "",
  status: "draft" as RuleProfileStatus,
  revision: 0,
  publishedAt: null as number | null,
  publishedName: null as string | null,
  publicBaseUrl: "",
  hasUnpublishedChanges: false,
  links: null as RuleProfileLinks | null,
  accessCount: 0,
  lastAccessAt: null as number | null,
  updatedAt: 0,
});

const infoOpen = ref(false);

const previewOpen = ref(false);
const previewFormat = ref<"ini" | "yaml" | "list">("ini");
const previewContent = ref("");
const previewError = ref("");
const previewValidation = ref<RuleValidation | null>(null);
const previewLoading = ref(false);

const pendingAction = ref<"unpublish" | "reset" | "discard" | null>(null);
const confirming = ref(false);

function errorMessage(err: unknown, fallback = t("未知错误")) {
  return err instanceof Error ? err.message : fallback;
}

function splitEntries(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split(/[\n`]+/)) {
    const value = raw.trim();
    if (!value || seen.has(value)) continue;
    seen.add(value);
    out.push(value);
  }
  return out;
}

function editableGroup(group: RuleProxyGroup): EditableGroup {
  return {
    name: group.name ?? "",
    kind: group.kind || "select",
    entriesText: (group.entries ?? []).join("\n"),
    url: group.url ?? "",
    interval: Number(group.interval) || 300,
    timeout: Number(group.timeout) || 0,
    tolerance: Number(group.tolerance) || 0,
  };
}

function editableProvider(provider: RuleProvider): RuleProvider {
  return {
    name: provider.name ?? "",
    behavior: provider.behavior || "classical",
    format: provider.format || "text",
    url: provider.url ?? "",
    interval: Number(provider.interval) || 86400,
  };
}

function buildContent(): RuleProfileContent {
  const rules = editor.rulesText
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#") && !line.startsWith(";") && !line.startsWith("//"));
  return {
    proxyGroups: editor.groups.map((group) => ({
      name: group.name.trim(),
      kind: group.kind,
      entries: splitEntries(group.entriesText),
      url: group.url.trim(),
      interval: Number(group.interval) || 300,
      timeout: Number(group.timeout) || 0,
      tolerance: Number(group.tolerance) || 0,
    })),
    ruleProviders: editor.providers.map((provider) => ({
      name: provider.name.trim(),
      behavior: provider.behavior,
      format: provider.format,
      url: provider.url.trim(),
      interval: Number(provider.interval) || 86400,
    })),
    rules,
  };
}

function editorPayload(): RuleProfileInput {
  return {
    name: editor.name.trim(),
    description: editor.description.trim(),
    enabled: editor.enabled,
    listedOnPublicPage: editor.listedOnPublicPage,
    content: buildContent(),
  };
}

function editorSnapshot() {
  return JSON.stringify(editorPayload());
}

const isDirty = computed(() => editorSnapshot() !== baseline.value);
const validationStale = computed(
  () => Boolean(validation.value) && validatedSnapshot.value !== editorSnapshot(),
);

const currentStatus = computed<RuleProfileStatus>(() => {
  if (!editor.enabled) return "disabled";
  if (editor.status === "published") return "published";
  if (editor.status === "offline") return "offline";
  return "draft";
});

const statusText = computed(() => {
  switch (currentStatus.value) {
    case "published":
      return t("已发布");
    case "offline":
      return t("已下线");
    case "disabled":
      return t("已停用");
    default:
      return t("草稿");
  }
});

const statusClass = computed(() => {
  if (currentStatus.value === "published") return "st-pill--ok";
  if (currentStatus.value === "offline") return "st-pill--warn";
  if (currentStatus.value === "disabled") return "st-pill--danger";
  return "";
});

const effectivePublicBase = computed(() =>
  (editor.publicBaseUrl || "").trim().replace(/\/+$/, ""),
);

function absoluteLink(path: string) {
  return effectivePublicBase.value ? `${effectivePublicBase.value}${path}` : path;
}

const publishedLinks = computed(() => {
  const links = editor.links;
  if (!links) return [];
  return [
    { format: "ini" as const, label: t("远程配置（INI）"), path: links.ini, hint: t("用于 /sub?config= 参数") },
    { format: "yaml" as const, label: t("规则集（YAML）"), path: links.yaml, hint: t("Clash / Mihomo rule-provider") },
    { format: "list" as const, label: t("规则集（LIST）"), path: links.list, hint: t("纯文本规则列表") },
  ];
});

const pendingTitle = computed(() => {
  switch (pendingAction.value) {
    case "unpublish":
      return t("下线规则方案");
    case "reset":
      return t("重置发布令牌");
    case "discard":
      return t("放弃未保存的修改");
    default:
      return "";
  }
});

const pendingMessage = computed(() => {
  switch (pendingAction.value) {
    case "unpublish":
      return t("确认下线规则方案「{name}」吗？公开链接会立即返回 404，草稿和导出内容会保留。", {
        name: editor.name.trim() || t("未命名规则方案"),
      });
    case "reset":
      return t("确认重置「{name}」的发布令牌吗？旧的公开链接会立即失效，需重新分发新地址。", {
        name: editor.name.trim() || t("未命名规则方案"),
      });
    case "discard":
      return t("当前有未保存的修改，确认放弃并返回列表吗？");
    default:
      return "";
  }
});

const pendingConfirmLabel = computed(() => {
  switch (pendingAction.value) {
    case "unpublish":
      return t("下线");
    case "reset":
      return t("重置令牌");
    case "discard":
      return t("放弃修改");
    default:
      return t("确认");
  }
});

function applyDetail(detail: RuleProfileDetail) {
  editor.id = detail.id;
  editor.name = detail.name;
  editor.description = detail.description;
  editor.enabled = detail.enabled;
  editor.listedOnPublicPage = detail.listedOnPublicPage;
  editor.groups = detail.content.proxyGroups.map(editableGroup);
  editor.providers = detail.content.ruleProviders.map(editableProvider);
  editor.rulesText = detail.content.rules.join("\n");
  editor.token = detail.token;
  editor.status = detail.status;
  editor.revision = detail.revision;
  editor.publishedAt = detail.publishedAt;
  editor.publishedName = detail.publishedName;
  editor.publicBaseUrl = detail.publicBaseUrl || editor.publicBaseUrl;
  editor.hasUnpublishedChanges = detail.hasUnpublishedChanges;
  editor.links = detail.links;
  editor.accessCount = detail.accessCount;
  editor.lastAccessAt = detail.lastAccessAt;
  editor.updatedAt = detail.updatedAt;
  validation.value = detail.validation;
  const snapshot = editorSnapshot();
  baseline.value = snapshot;
  validatedSnapshot.value = snapshot;
  previewOpen.value = false;
}

function applyDefault() {
  editor.id = null;
  editor.name = "";
  editor.description = "";
  editor.enabled = true;
  editor.listedOnPublicPage = true;
  const template = props.defaultContent;
  editor.groups = template ? template.proxyGroups.map(editableGroup) : [];
  editor.providers = template ? template.ruleProviders.map(editableProvider) : [];
  editor.rulesText = template ? template.rules.join("\n") : "";
  editor.token = "";
  editor.status = "draft";
  editor.revision = 0;
  editor.publishedAt = null;
  editor.publishedName = null;
  editor.publicBaseUrl = "";
  editor.hasUnpublishedChanges = false;
  editor.links = null;
  editor.accessCount = 0;
  editor.lastAccessAt = null;
  editor.updatedAt = 0;
  validation.value = null;
  const snapshot = editorSnapshot();
  baseline.value = snapshot;
  validatedSnapshot.value = "";
  infoOpen.value = false;
}

async function load() {
  loading.value = true;
  try {
    if (props.profileId === null) {
      applyDefault();
    } else {
      const detail = await api.ruleProfile(props.profileId);
      applyDetail(detail);
    }
  } catch (err) {
    emit("notify", t("加载规则方案失败：{reason}", { reason: errorMessage(err) }), "err");
    emit("back");
  } finally {
    loading.value = false;
  }
}

async function persistDraft(silent = false): Promise<RuleProfileDetail | null> {
  if (saving.value) return null;
  saving.value = true;
  const wasNew = editor.id === null;
  try {
    const payload = editorPayload();
    const saved = editor.id
      ? await api.updateRuleProfile(editor.id, payload)
      : await api.createRuleProfile(payload);
    applyDetail(saved);
    if (!silent) {
      emit(
        "notify",
        wasNew
          ? t("规则方案「{name}」已创建", { name: saved.name })
          : t("规则方案已保存"),
        "ok",
      );
    }
    return saved;
  } catch (err) {
    emit("notify", t("保存失败：{reason}", { reason: errorMessage(err) }), "err");
    return null;
  } finally {
    saving.value = false;
  }
}

async function saveDraft() {
  await persistDraft(false);
}

async function validateProfile() {
  if (validating.value) return null;
  validating.value = true;
  try {
    const snapshot = editorSnapshot();
    const res = await api.validateRuleProfile({
      name: editor.name,
      description: editor.description,
      content: buildContent(),
    });
    validation.value = res.validation;
    validatedSnapshot.value = snapshot;
    if (res.validation.valid) {
      const count = res.validation.warnings.length;
      emit(
        "notify",
        count > 0
          ? t("校验通过，有 {count} 条提示", { count })
          : t("规则校验通过"),
        "ok",
      );
    } else {
      emit(
        "notify",
        t("规则校验未通过，发现 {count} 个错误", { count: res.validation.errors.length }),
        "err",
      );
    }
    return res.validation;
  } catch (err) {
    emit("notify", t("校验失败：{reason}", { reason: errorMessage(err) }), "err");
    return null;
  } finally {
    validating.value = false;
  }
}

async function publishProfile() {
  if (publishing.value || saving.value) return;
  publishing.value = true;
  try {
    if (!editor.id || isDirty.value) {
      const saved = await persistDraft(true);
      if (!saved) return;
    }
    const id = editor.id;
    if (!id) return;
    const res = await api.validateRuleProfile({
      name: editor.name,
      description: editor.description,
      content: buildContent(),
    });
    validation.value = res.validation;
    validatedSnapshot.value = editorSnapshot();
    if (!res.validation.valid) {
      emit("notify", t("规则校验未通过，请先修复错误再发布"), "err");
      return;
    }
    const published = await api.publishRuleProfile(id);
    applyDetail(published);
    emit(
      "notify",
      t("已发布规则方案「{name}」（版本 {revision}）", {
        name: published.name,
        revision: published.revision,
      }),
      "ok",
    );
  } catch (err) {
    emit("notify", t("发布失败：{reason}", { reason: errorMessage(err) }), "err");
  } finally {
    publishing.value = false;
  }
}

function goBack() {
  if (isDirty.value) {
    pendingAction.value = "discard";
    return;
  }
  emit("back");
}

async function runPendingAction() {
  const action = pendingAction.value;
  if (!action || confirming.value) return;
  confirming.value = true;
  try {
    if (action === "discard") {
      pendingAction.value = null;
      emit("back");
    } else if (action === "unpublish") {
      if (!editor.id) return;
      const updated = await api.unpublishRuleProfile(editor.id);
      applyDetail(updated);
      emit("notify", t("规则方案已下线"), "ok");
      pendingAction.value = null;
    } else if (action === "reset") {
      if (!editor.id) return;
      const updated = await api.resetRuleProfileToken(editor.id);
      applyDetail(updated);
      emit("notify", t("发布令牌已重置，旧链接已失效"), "ok");
      pendingAction.value = null;
    }
  } catch (err) {
    emit("notify", t("操作失败：{reason}", { reason: errorMessage(err) }), "err");
    pendingAction.value = null;
  } finally {
    confirming.value = false;
  }
}

async function copyText(text: string, key: string, okMessage: string) {
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", okMessage, "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function downloadExport(format: "json" | "ini" | "yaml" | "list") {
  if (!editor.id) {
    emit("notify", t("请先保存草稿后再导出"), "err");
    return;
  }
  if (exporting.value) return;
  exporting.value = format;
  try {
    const { blob, filename } = await api.exportRuleProfile(editor.id, format, "draft");
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = filename;
    document.body.appendChild(link);
    link.click();
    link.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    emit("notify", t("已导出 {format} 文件", { format: format.toUpperCase() }), "ok");
  } catch (err) {
    emit("notify", t("导出失败：{reason}", { reason: errorMessage(err) }), "err");
  } finally {
    exporting.value = "";
  }
}

async function loadPreview(format: "ini" | "yaml" | "list") {
  previewFormat.value = format;
  previewLoading.value = true;
  previewError.value = "";
  try {
    const snapshot = editorSnapshot();
    const res = await api.previewRuleProfile({
      name: editor.name,
      revision: editor.revision,
      format,
      content: buildContent(),
    });
    previewContent.value = res.content;
    previewValidation.value = res.validation;
    validation.value = res.validation;
    validatedSnapshot.value = snapshot;
  } catch (err) {
    previewContent.value = "";
    previewValidation.value = null;
    previewError.value = errorMessage(err);
  } finally {
    previewLoading.value = false;
  }
}

function openPreview() {
  previewOpen.value = true;
  previewContent.value = "";
  previewValidation.value = null;
  previewError.value = "";
  void loadPreview("ini");
}

function formatStatusTime(value: number | null) {
  return value ? formatFullTime(value) : t("尚未发布");
}

function handleNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
}

function beforeUnload(event: BeforeUnloadEvent) {
  if (!isDirty.value) return;
  event.preventDefault();
  event.returnValue = "";
}

watch(
  () => isDirty.value,
  (dirty) => {
    emit("dirtyChange", dirty, dirty ? 1 : 0);
  },
  { immediate: true },
);

onMounted(() => {
  window.addEventListener("beforeunload", beforeUnload);
  void load();
});

onBeforeUnmount(() => {
  window.removeEventListener("beforeunload", beforeUnload);
  emit("dirtyChange", false, 0);
});

defineExpose({ isDirty });
</script>

<template>
  <div class="st-page st-rule-editor">
    <UiPageLoading v-if="loading" :label="t('正在加载规则方案...')" />
    <template v-else>
      <section class="st-card st-rule-editor-bar">
        <div class="st-rule-editor-bar-main">
          <UiButton variant="quiet" size="sm" :title="t('返回列表')" :aria-label="t('返回列表')" @click="goBack">
            <ArrowLeft class="h-3.5 w-3.5" />
            <span class="hidden sm:inline">{{ t("返回列表") }}</span>
          </UiButton>
          <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-1.5">
              <h2 class="break-words font-display text-[1.02rem] font-semibold text-ink">
                {{ editor.name.trim() || t("新建规则方案") }}
              </h2>
              <el-tag class="st-pill st-pill--dot" :class="statusClass">{{ statusText }}</el-tag>
              <el-tag v-if="isDirty" class="st-pill st-pill--warn">{{ t("有未保存修改") }}</el-tag>
              <el-tag v-else-if="editor.status === 'published' && editor.hasUnpublishedChanges" class="st-pill st-pill--warn">
                {{ t("有未发布修改") }}
              </el-tag>
              <el-tag v-if="editor.revision > 0" class="st-pill">{{ t("版本 {revision}", { revision: editor.revision }) }}</el-tag>
            </div>
            <p class="st-rule-editor-sub">
              {{ t("编辑草稿并保存后，点击「发布」才会更新公开地址与公开页远程配置。") }}
            </p>
          </div>
        </div>
        <div class="st-rule-editor-actions">
          <UiButton variant="quiet" size="sm" @click="infoOpen = true">
            <FileText class="h-3.5 w-3.5" />
            {{ t("方案与发布") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" :loading="validating" :disabled="saving || publishing" @click="validateProfile">
            <ClipboardCheck v-if="!validating" class="h-3.5 w-3.5" />
            {{ t("校验") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" :loading="saving" :disabled="publishing" @click="saveDraft">
            <Save v-if="!saving" class="h-3.5 w-3.5" />
            {{ t("保存草稿") }}
          </UiButton>
          <UiButton variant="primary" size="sm" :loading="publishing" :disabled="saving || validating" @click="publishProfile">
            <Rocket v-if="!publishing" class="h-3.5 w-3.5" />
            {{ editor.status === "published" ? t("更新发布") : t("发布") }}
          </UiButton>
        </div>
      </section>

      <RuleCanvasEditor
        :rules-text="editor.rulesText"
        :groups="editor.groups"
        :providers="editor.providers"
        :validation="validation"
        :validation-stale="validationStale"
        @update:rules-text="editor.rulesText = $event"
        @update:groups="editor.groups = $event"
        @update:providers="editor.providers = $event"
        @notify="handleNotify"
      />
    </template>

    <UiDialog
      :open="infoOpen"
      :title="t('方案与发布')"
      :description="t('管理方案基本信息、公开状态、发布地址与导出。')"
      size="lg"
      @update:open="(value) => !value && (infoOpen = false)"
    >
      <div class="st-rule-info-dialog">
        <section class="st-rule-info-section">
          <header class="st-rule-info-head">
            <span class="st-head-icon st-head-icon--blue"><FileText class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h3 class="st-settings-block-title">{{ t("基本信息") }}</h3>
              <p class="st-rule-info-hint">{{ t("名称与说明会随发布快照同步到公开页远程配置。") }}</p>
            </div>
          </header>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label st-label--required">{{ t("方案名称") }}</label>
              <el-input
                v-model="editor.name"
                maxlength="80"
                :placeholder="t('例如 主力分流规则')"
                :aria-label="t('方案名称')"
              />
            </div>
            <div>
              <label class="st-label">{{ t("说明（可选）") }}</label>
              <el-input
                v-model="editor.description"
                maxlength="500"
                :placeholder="t('记录规则用途、适用场景或维护说明')"
                :aria-label="t('说明')"
              />
            </div>
            <div class="st-rule-info-switch flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
              <div class="min-w-0">
                <p class="text-xs font-medium text-ink">{{ t("启用规则方案") }}</p>
                <p class="st-rule-info-hint">{{ t("停用后公开链接立即返回 404，草稿与发布快照保留。") }}</p>
              </div>
              <UiSwitch v-model="editor.enabled" :label="t('启用规则方案')" />
            </div>
            <div class="st-rule-info-switch flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
              <div class="min-w-0">
                <p class="text-xs font-medium text-ink">{{ t("展示在公开页") }}</p>
                <p class="st-rule-info-hint">{{ t("发布后自动出现在公开页远程配置的「本站规则」分组中。") }}</p>
              </div>
              <UiSwitch v-model="editor.listedOnPublicPage" :label="t('展示在公开页')" />
            </div>
          </div>
        </section>

        <section class="st-rule-info-section">
          <header class="st-rule-info-head">
            <span class="st-head-icon st-head-icon--rose"><Rocket class="h-3.5 w-3.5" /></span>
            <div class="min-w-0 flex-1">
              <h3 class="st-settings-block-title">{{ t("发布与导出") }}</h3>
              <p class="st-rule-info-hint">
                {{ t("发布后生成只读快照；后续修改草稿不会影响公网地址，需再次点击「更新发布」。") }}
              </p>
            </div>
            <el-tag class="st-pill st-pill--dot shrink-0" :class="statusClass">{{ statusText }}</el-tag>
          </header>

          <div class="mb-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-ink-3">
            <span>{{ t("当前版本：{revision}", { revision: editor.revision }) }}</span>
            <span>{{ t("最近发布：{time}", { time: formatStatusTime(editor.publishedAt) }) }}</span>
            <span v-if="editor.publishedName && editor.publishedName !== editor.name">
              {{ t("已发布名称：{name}", { name: editor.publishedName }) }}
            </span>
            <span v-if="editor.lastAccessAt">
              {{ t("累计拉取 {count} 次 · 最近 {time}", { count: editor.accessCount, time: formatTime(editor.lastAccessAt) }) }}
            </span>
          </div>

          <div v-if="publicRulesEnabled === false" class="st-rule-service-warn" role="status">
            <CircleAlert class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>
              {{ t("规则发布服务当前已关闭：所有 /rules/* 公开链接（包括已发布内容）均返回 404，公开页也不会展示「本站规则」分组；发布快照仍会保留。") }}
            </span>
          </div>

          <div v-if="editor.links" class="space-y-2.5">
            <div
              v-for="link in publishedLinks"
              :key="link.format"
              class="st-rule-link-row"
            >
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="text-xs font-medium text-ink">{{ link.label }}</span>
                  <span class="text-[11px] text-ink-3">{{ link.hint }}</span>
                </div>
                <code class="mono mt-1 block break-all text-[11.5px] leading-relaxed text-ink">{{ absoluteLink(link.path) }}</code>
              </div>
              <UiButton
                variant="ghost"
                size="sm"
                class="shrink-0"
                :title="t('复制地址')"
                :aria-label="t('复制地址')"
                @click="copyText(absoluteLink(link.path), `rule-link-${link.format}`, t('已复制{format}地址', { format: link.label }))"
              >
                <Check v-if="isCopied(`rule-link-${link.format}`)" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ t("复制") }}
              </UiButton>
            </div>
            <p v-if="!effectivePublicBase" class="st-hint">
              {{ t("当前未配置公开访问地址，显示相对路径；可在「公开服务配置 → 更多设置 → 短链」中设置公开访问地址以拼接完整链接。") }}
            </p>
            <p class="st-hint">
              {{ t("使用 INI 地址作为 /sub 的 config 参数即可应用这些规则；发布并勾选「展示在公开页」后会出现在公开页远程配置的本站规则分组。") }}
            </p>
          </div>
          <p v-else class="rounded-field border border-dashed border-line bg-soft px-3 py-3 text-xs text-ink-3">
            {{ t("尚未保存草稿；保存并发布后会在这里生成 INI / YAML / LIST 地址。") }}
          </p>

          <div class="mt-3 flex flex-wrap items-center gap-2 border-t border-line pt-3">
            <UiButton variant="quiet" size="sm" @click="openPreview">
              <SquareCode class="h-3.5 w-3.5" />
              {{ t("预览生成结果") }}
            </UiButton>
            <UiButton
              variant="quiet"
              size="sm"
              :loading="exporting === 'json'"
              :disabled="!editor.id || Boolean(exporting)"
              @click="downloadExport('json')"
            >
              <Download v-if="exporting !== 'json'" class="h-3.5 w-3.5" />
              {{ t("导出 JSON") }}
            </UiButton>
            <UiButton
              variant="quiet"
              size="sm"
              :loading="exporting === 'ini'"
              :disabled="!editor.id || Boolean(exporting)"
              @click="downloadExport('ini')"
            >
              <Download v-if="exporting !== 'ini'" class="h-3.5 w-3.5" />
              {{ t("导出 INI") }}
            </UiButton>
            <UiButton
              variant="quiet"
              size="sm"
              :loading="exporting === 'yaml'"
              :disabled="!editor.id || Boolean(exporting)"
              @click="downloadExport('yaml')"
            >
              <Download v-if="exporting !== 'yaml'" class="h-3.5 w-3.5" />
              {{ t("导出 YAML") }}
            </UiButton>
            <UiButton
              variant="quiet"
              size="sm"
              :loading="exporting === 'list'"
              :disabled="!editor.id || Boolean(exporting)"
              @click="downloadExport('list')"
            >
              <Download v-if="exporting !== 'list'" class="h-3.5 w-3.5" />
              {{ t("导出 LIST") }}
            </UiButton>
            <UiButton
              v-if="editor.status === 'published'"
              variant="ghost"
              size="sm"
              :disabled="!editor.id"
              @click="pendingAction = 'unpublish'"
            >
              <CircleAlert class="h-3.5 w-3.5" />
              {{ t("下线") }}
            </UiButton>
            <UiButton
              v-if="editor.id"
              variant="ghost"
              size="sm"
              @click="pendingAction = 'reset'"
            >
              <RefreshCw class="h-3.5 w-3.5" />
              {{ t("重置令牌") }}
            </UiButton>
          </div>
          <p class="st-hint">
            {{ t("导出文件始终为当前已保存草稿（JSON 可用于导入备份）；公开地址与已发布导出以最近一次发布快照为准。") }}
          </p>
        </section>
      </div>
      <template #footer>
        <UiButton variant="quiet" size="sm" @click="infoOpen = false">{{ t("关闭") }}</UiButton>
        <UiButton variant="quiet" size="sm" :loading="saving" :disabled="publishing" @click="saveDraft">
          <Save v-if="!saving" class="h-3.5 w-3.5" />
          {{ t("保存草稿") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="previewOpen"
      :title="t('生成结果预览')"
      :description="t('预览当前草稿生成的 subconverter 外部配置或 Clash 规则集，不会保存或发布。')"
      size="xl"
      @update:open="(value) => !value && (previewOpen = false)"
    >
      <div class="st-preview-tabs">
        <UiButton
          v-for="format in (['ini', 'yaml', 'list'] as const)"
          :key="format"
          size="sm"
          :variant="previewFormat === format ? 'primary' : 'quiet'"
          :disabled="previewLoading"
          @click="loadPreview(format)"
        >
          {{ format === "ini" ? t("远程配置 INI") : format === "yaml" ? t("规则集 YAML") : t("规则集 LIST") }}
        </UiButton>
      </div>
      <div v-if="previewLoading" class="py-8 text-center text-xs text-ink-3">{{ t("正在生成预览...") }}</div>
      <el-alert v-else-if="previewError" :title="previewError" type="error" :closable="false" show-icon class="st-el-alert" />
      <div v-else-if="previewValidation && !previewValidation.valid" class="st-rule-validation">
        <div class="flex items-center gap-2">
          <CircleAlert class="h-4 w-4 shrink-0 text-danger" />
          <span class="text-xs font-semibold text-ink">
            {{ t("规则校验未通过（{count} 个错误），修复后才能生成预览", { count: previewValidation.errors.length }) }}
          </span>
        </div>
        <ul class="st-rule-issue-list">
          <li v-for="(issue, index) in previewValidation.errors" :key="`preview-error-${index}`" class="is-error">
            <span>{{ issue.message }}</span>
          </li>
        </ul>
      </div>
      <template v-else>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <p class="st-hint !mb-0">
            {{ previewFormat === "yaml" || previewFormat === "list" ? t("规则集导出会省略策略字段、MATCH 与 RULE-SET/逻辑规则。") : t("可直接作为 /sub?config= 的外部配置地址内容。") }}
          </p>
          <UiButton variant="ghost" size="sm" :disabled="!previewContent" @click="copyText(previewContent, 'rule-preview', t('已复制预览内容'))">
            <Check v-if="isCopied('rule-preview')" class="h-3.5 w-3.5" />
            <Copy v-else class="h-3.5 w-3.5" />
            {{ isCopied("rule-preview") ? t("已复制") : t("复制预览") }}
          </UiButton>
        </div>
        <pre class="st-code-preview">{{ previewContent }}</pre>
      </template>
      <template #footer>
        <UiButton variant="quiet" size="sm" @click="previewOpen = false">{{ t("关闭") }}</UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingAction !== null"
      :title="pendingTitle"
      :message="pendingMessage"
      :confirm-label="pendingConfirmLabel"
      :loading="confirming"
      @update:open="(value) => !value && (pendingAction = null)"
      @confirm="runPendingAction"
    />
  </div>
</template>

<style scoped>
.st-rule-editor {
  gap: 12px;
}

@media (min-width: 1024px) {
  .st-rule-editor {
    flex: 1 1 0;
    min-height: 0;
  }

  .st-rule-editor-bar {
    flex: none;
  }

  .st-rule-editor :deep(.st-rule-canvas-editor) {
    flex: 1 1 0;
    min-height: 0;
  }
}

.st-rule-editor-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 16px;
}

.st-rule-editor-bar-main {
  display: flex;
  flex: 1 1 320px;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
}

.st-rule-editor-sub {
  margin: 4px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.6;
}

.st-rule-editor-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  width: 100%;
}

@media (min-width: 640px) {
  .st-rule-editor-actions {
    width: auto;
    justify-content: flex-end;
  }
}

.st-rule-editor :deep(.st-btn) {
  min-height: 34px;
}

.st-rule-info-dialog {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.st-rule-info-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.st-rule-info-head {
  display: flex;
  align-items: flex-start;
  gap: 8px;
}

.st-rule-info-hint {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.55;
}

.st-rule-service-warn {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 9px 11px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 38%, var(--st-line));
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
  color: var(--st-warn);
  font-size: 11.5px;
  line-height: 1.55;
}

.st-rule-info-switch .st-rule-info-hint {
  margin-top: 1px;
}

.st-rule-validation {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-rule-issue-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 220px;
  margin: 0;
  padding: 0;
  overflow: auto;
  list-style: none;
  font-size: 11.5px;
  line-height: 1.55;
}

.st-rule-issue-list li {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  min-width: 0;
}

.st-rule-issue-list li.is-error {
  color: var(--st-danger, #dc2626);
}

.st-rule-link-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}

.st-preview-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 10px;
}

.st-code-preview {
  max-height: 52vh;
  margin: 8px 0 0;
  padding: 12px;
  overflow: auto;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink);
  font-family: "JetBrains Mono Variable", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  line-height: 1.6;
  white-space: pre;
}

@media (max-width: 639px) {
  .st-rule-editor :deep(.st-btn) {
    min-height: 36px;
  }

  .st-rule-editor-bar {
    padding: 12px;
  }

  .st-rule-info-section {
    padding: 12px;
  }

  .st-rule-link-row {
    flex-direction: column;
  }

  .st-code-preview {
    max-height: 46vh;
  }
}
</style>
