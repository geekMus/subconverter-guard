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
  RuleTestResult,
  RuleValidation,
} from "@shared/types";
import {
  ArrowLeft,
  Check,
  CheckCircle2,
  CircleAlert,
  ClipboardCheck,
  Copy,
  Download,
  FileText,
  Play,
  Plus,
  RefreshCw,
  Rocket,
  Save,
  SquareCode,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  profileId: number | null;
  defaultContent: RuleProfileContent | null;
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

const builder = reactive({
  type: "DOMAIN-SUFFIX",
  payload: "",
  target: "",
  noResolve: false,
});

const RULE_TYPES = [
  "DOMAIN",
  "DOMAIN-SUFFIX",
  "DOMAIN-KEYWORD",
  "DOMAIN-REGEX",
  "DOMAIN-WILDCARD",
  "IP-CIDR",
  "IP-CIDR6",
  "IP-ASN",
  "GEOIP",
  "GEOSITE",
  "SRC-IP-CIDR",
  "SRC-GEOIP",
  "DST-PORT",
  "SRC-PORT",
  "PROCESS-NAME",
  "PROCESS-PATH",
  "RULE-SET",
  "AND",
  "OR",
  "NOT",
  "NETWORK",
  "UID",
  "SUB-RULE",
  "INNER",
  "MATCH",
  "FINAL",
];
const BUILTIN_TARGETS = ["DIRECT", "REJECT", "REJECT-DROP", "PASS"];

const GROUP_KIND_OPTIONS = computed(() => [
  { value: "select", label: t("手动选择（select）") },
  { value: "url-test", label: t("自动测速（url-test）") },
  { value: "fallback", label: t("故障转移（fallback）") },
  { value: "load-balance", label: t("负载均衡（load-balance）") },
]);
const BEHAVIOR_OPTIONS = computed(() => [
  { value: "classical", label: t("classical（完整规则）") },
  { value: "domain", label: t("domain（域名列表）") },
  { value: "ipcidr", label: t("ipcidr（IP 网段）") },
]);
const FORMAT_OPTIONS = computed(() => [
  { value: "text", label: t("text（纯文本列表）") },
  { value: "yaml", label: t("yaml（规则集 YAML）") },
]);

const testValue = ref("");
const testing = ref(false);
const testResult = ref<RuleTestResult | null>(null);
const testError = ref("");

const previewOpen = ref(false);
const previewFormat = ref<"ini" | "yaml" | "list">("ini");
const previewContent = ref("");
const previewError = ref("");
const previewValidation = ref<RuleValidation | null>(null);
const previewLoading = ref(false);

const pendingAction = ref<"unpublish" | "reset" | "discard" | null>(null);
const confirming = ref(false);

const rulesTextareaRef = ref<HTMLTextAreaElement | null>(null);
const rulesGutterRef = ref<HTMLElement | null>(null);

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

const localStats = computed(() => {
  const content = buildContent();
  return {
    rules: content.rules.length,
    groups: content.proxyGroups.length,
    providers: content.ruleProviders.length,
  };
});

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

const builderNeedsPayload = computed(() => builder.type !== "MATCH" && builder.type !== "FINAL");
const builderSupportsNoResolve = computed(() =>
  ["IP-CIDR", "IP-CIDR6", "SRC-IP-CIDR", "GEOIP", "SRC-GEOIP"].includes(builder.type),
);
const builderTargets = computed(() => {
  const names = editor.groups.map((group) => group.name.trim()).filter(Boolean);
  return Array.from(new Set([...names, ...BUILTIN_TARGETS]));
});
const providerNames = computed(() =>
  editor.providers.map((provider) => provider.name.trim()).filter(Boolean),
);

const lineNumbers = computed(() => {
  const count = editor.rulesText.split(/\r?\n/).length;
  return Array.from({ length: Math.max(count, 1) }, (_, index) => index + 1).join("\n");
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
  testResult.value = null;
  testError.value = "";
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
  builder.target = "";
  builder.payload = "";
  builder.noResolve = false;
  testValue.value = "";
  testResult.value = null;
  testError.value = "";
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

function addGroup() {
  editor.groups.push({
    name: "",
    kind: "select",
    entriesText: "",
    url: "",
    interval: 300,
    timeout: 0,
    tolerance: 0,
  });
}

function removeGroup(index: number) {
  editor.groups.splice(index, 1);
}

function addProvider() {
  editor.providers.push({
    name: "",
    behavior: "classical",
    format: "text",
    url: "",
    interval: 86400,
  });
}

function removeProvider(index: number) {
  editor.providers.splice(index, 1);
}

function addBuilderRule() {
  const target = builder.target.trim();
  if (!target) {
    emit("notify", t("请填写策略或策略组"), "err");
    return;
  }
  let line: string;
  if (builder.type === "MATCH" || builder.type === "FINAL") {
    line = `${builder.type},${target}`;
  } else {
    const payload = builder.payload.trim();
    if (!payload) {
      emit("notify", t("请填写匹配内容"), "err");
      return;
    }
    const parts = [builder.type, payload, target];
    if (builder.noResolve && builderSupportsNoResolve.value) parts.push("no-resolve");
    line = parts.join(",");
  }
  const lines = editor.rulesText.split(/\r?\n/);
  if (builder.type === "MATCH" || builder.type === "FINAL") {
    lines.push(line);
  } else {
    let insertAt = lines.length;
    for (let index = lines.length - 1; index >= 0; index -= 1) {
      const text = (lines[index] ?? "").trim();
      if (/^(MATCH|FINAL)\s*,/i.test(text)) {
        insertAt = index;
        break;
      }
    }
    lines.splice(insertAt, 0, line);
  }
  editor.rulesText = lines.join("\n").replace(/^\n+|\n+$/g, "");
  builder.payload = "";
  builder.noResolve = false;
  emit("notify", t("已添加规则"), "ok");
}

async function runRuleTest() {
  if (testing.value) return;
  testing.value = true;
  testError.value = "";
  try {
    const res = await api.testRuleProfile({ content: buildContent(), value: testValue.value });
    testResult.value = res.result;
  } catch (err) {
    testResult.value = null;
    testError.value = errorMessage(err);
  } finally {
    testing.value = false;
  }
}

function syncRulesScroll() {
  if (rulesGutterRef.value && rulesTextareaRef.value) {
    rulesGutterRef.value.scrollTop = rulesTextareaRef.value.scrollTop;
  }
}

function formatStatusTime(value: number | null) {
  return value ? formatFullTime(value) : t("尚未发布");
}

function beforeUnload(event: BeforeUnloadEvent) {
  if (!isDirty.value) return;
  event.preventDefault();
  event.returnValue = "";
}

watch(
  () => editorSnapshot(),
  () => {
    testResult.value = null;
    testError.value = "";
  },
);

watch(
  () => isDirty.value,
  (dirty) => {
    emit("dirtyChange", dirty, dirty ? 1 : 0);
  },
  { immediate: true },
);

watch(testValue, () => {
  testResult.value = null;
  testError.value = "";
});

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
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="flex min-w-0 flex-1 items-start gap-2.5">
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
            <p class="mt-1 text-[11.5px] leading-relaxed text-ink-3">
              {{ t("编辑草稿并保存后，点击「发布」才会更新公开地址与公开页远程配置。") }}
            </p>
          </div>
        </div>
        <div class="flex w-full flex-wrap items-center gap-2 sm:w-auto sm:justify-end">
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

      <section class="st-card p-4">
        <header class="mb-3 flex items-center gap-2">
          <span class="st-head-icon st-head-icon--blue"><FileText class="h-3.5 w-3.5" /></span>
          <div>
            <h3 class="st-settings-block-title">{{ t("基本信息") }}</h3>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("名称与说明会随发布快照同步到公开页远程配置。") }}</p>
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
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div class="min-w-0">
              <p class="text-xs font-medium text-ink">{{ t("启用规则方案") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("停用后公开链接立即返回 404，草稿与发布快照保留。") }}</p>
            </div>
            <UiSwitch v-model="editor.enabled" :label="t('启用规则方案')" />
          </div>
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div class="min-w-0">
              <p class="text-xs font-medium text-ink">{{ t("展示在公开页") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("发布后自动出现在公开页远程配置的「本站规则」分组中。") }}</p>
            </div>
            <UiSwitch v-model="editor.listedOnPublicPage" :label="t('展示在公开页')" />
          </div>
        </div>
      </section>

      <section class="st-card p-4">
        <header class="mb-3 flex flex-wrap items-start justify-between gap-2">
          <div class="flex min-w-0 items-start gap-2">
            <span class="st-head-icon st-head-icon--violet"><SquareCode class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h3 class="st-settings-block-title">{{ t("策略组") }}</h3>
              <p class="st-hint !mb-0 !mt-0.5">
                {{ t("生成 subconverter 外部配置中的 custom_proxy_group；成员填写组名、DIRECT/REJECT 或匹配节点的正则（如 .*）。") }}
              </p>
            </div>
          </div>
          <UiButton variant="quiet" size="sm" @click="addGroup">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加策略组") }}
          </UiButton>
        </header>
        <p v-if="editor.groups.length === 0" class="rounded-field border border-dashed border-line bg-soft px-3 py-3 text-xs text-ink-3">
          {{ t("尚未配置策略组；规则中的策略需为 DIRECT / REJECT / PASS 或已定义的策略组名称。") }}
        </p>
        <div v-else class="space-y-3">
          <article
            v-for="(group, index) in editor.groups"
            :key="index"
            class="rounded-field border border-line bg-soft p-3"
          >
            <div class="mb-2.5 flex items-center justify-between gap-2">
              <span class="text-xs font-semibold text-ink">{{ t("策略组 {index}", { index: index + 1 }) }}</span>
              <UiButton
                variant="danger-quiet"
                size="sm"
                :title="t('移除策略组')"
                :aria-label="t('移除策略组')"
                @click="removeGroup(index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span class="hidden sm:inline">{{ t("移除") }}</span>
              </UiButton>
            </div>
            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("策略组名称") }}</label>
                <el-input v-model="group.name" maxlength="80" :placeholder="t('例如 🚀 节点选择')" :aria-label="t('策略组名称')" />
              </div>
              <div>
                <label class="st-label">{{ t("类型") }}</label>
                <UiSelect v-model="group.kind" :options="GROUP_KIND_OPTIONS" :aria-label="t('策略组类型')" />
              </div>
              <div class="sm:col-span-2">
                <label class="st-label">{{ t("成员 / 匹配规则") }}</label>
                <el-input
                  v-model="group.entriesText"
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 8 }"
                  :placeholder="t('每行一个，或使用反引号分隔：DIRECT、♻️ 自动选择、.*')"
                  :aria-label="t('成员或匹配规则')"
                  spellcheck="false"
                />
                <p class="st-hint">{{ t("与当前或其他策略组同名的成员会自动添加 [] 前缀，其余内容按正则表达式输出。") }}</p>
              </div>
              <template v-if="group.kind !== 'select'">
                <div class="sm:col-span-2">
                  <label class="st-label">{{ t("测速地址") }}</label>
                  <el-input
                    v-model="group.url"
                    class="mono"
                    placeholder="http://www.gstatic.com/generate_204"
                    :aria-label="t('测速地址')"
                  />
                </div>
                <div>
                  <label class="st-label">{{ t("测试间隔（秒）") }}</label>
                  <el-input v-model.number="group.interval" type="number" min="1" max="86400" :aria-label="t('测试间隔')" />
                </div>
                <div class="grid grid-cols-2 gap-3">
                  <div>
                    <label class="st-label">{{ t("超时（秒）") }}</label>
                    <el-input v-model.number="group.timeout" type="number" min="0" max="3600" :aria-label="t('超时')" />
                  </div>
                  <div>
                    <label class="st-label">{{ t("容差（毫秒）") }}</label>
                    <el-input v-model.number="group.tolerance" type="number" min="0" max="100000" :aria-label="t('容差')" />
                  </div>
                </div>
              </template>
            </div>
          </article>
        </div>
      </section>

      <section class="st-card p-4">
        <header class="mb-3 flex flex-wrap items-start justify-between gap-2">
          <div class="flex min-w-0 items-start gap-2">
            <span class="st-head-icon st-head-icon--teal"><FileText class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h3 class="st-settings-block-title">{{ t("规则集引用") }}</h3>
              <p class="st-hint !mb-0 !mt-0.5">
                {{ t("供 RULE-SET 规则引用外部规则集；INI 输出 clash-classic/domain/ipcidr 地址，Clash 导出不包含外部规则集 URL。") }}
              </p>
            </div>
          </div>
          <UiButton variant="quiet" size="sm" @click="addProvider">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加规则集") }}
          </UiButton>
        </header>
        <p v-if="editor.providers.length === 0" class="rounded-field border border-dashed border-line bg-soft px-3 py-3 text-xs text-ink-3">
          {{ t("可选：未添加规则集时，仍可编写 DOMAIN / IP / GEOIP 等内联规则。") }}
        </p>
        <div v-else class="space-y-3">
          <article
            v-for="(provider, index) in editor.providers"
            :key="index"
            class="rounded-field border border-line bg-soft p-3"
          >
            <div class="mb-2.5 flex items-center justify-between gap-2">
              <span class="text-xs font-semibold text-ink">{{ t("规则集 {index}", { index: index + 1 }) }}</span>
              <UiButton
                variant="danger-quiet"
                size="sm"
                :title="t('移除规则集')"
                :aria-label="t('移除规则集')"
                @click="removeProvider(index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span class="hidden sm:inline">{{ t("移除") }}</span>
              </UiButton>
            </div>
            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("规则集名称") }}</label>
                <el-input v-model="provider.name" maxlength="80" :placeholder="t('例如 ads')" :aria-label="t('规则集名称')" />
              </div>
              <div class="grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label">{{ t("行为") }}</label>
                  <UiSelect v-model="provider.behavior" :options="BEHAVIOR_OPTIONS" :aria-label="t('规则集行为')" />
                </div>
                <div>
                  <label class="st-label">{{ t("格式") }}</label>
                  <UiSelect v-model="provider.format" :options="FORMAT_OPTIONS" :aria-label="t('规则集格式')" />
                </div>
              </div>
              <div class="sm:col-span-2">
                <label class="st-label">{{ t("规则集地址") }}</label>
                <el-input
                  v-model="provider.url"
                  class="mono"
                  placeholder="https://example.com/ads.list"
                  :aria-label="t('规则集地址')"
                />
              </div>
              <div>
                <label class="st-label">{{ t("更新间隔（秒）") }}</label>
                <el-input v-model.number="provider.interval" type="number" min="60" max="604800" :aria-label="t('更新间隔')" />
              </div>
            </div>
          </article>
        </div>
      </section>

      <section class="st-card p-4">
        <header class="mb-3 flex flex-wrap items-start justify-between gap-2">
          <div class="flex min-w-0 items-start gap-2">
            <span class="st-head-icon st-head-icon--green"><ListChecks class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h3 class="st-settings-block-title">{{ t("分流规则") }}</h3>
              <p class="st-hint !mb-0 !mt-0.5">
                {{ t("每行一条 Clash 规则（类型,内容,策略），最后一条需为 MATCH 或 FINAL；空行与 # / ; / // 注释会被忽略。") }}
              </p>
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-1.5">
            <el-tag class="st-pill">{{ t("规则 {count}", { count: localStats.rules }) }}</el-tag>
            <el-tag class="st-pill">{{ t("策略组 {count}", { count: localStats.groups }) }}</el-tag>
            <el-tag v-if="localStats.providers > 0" class="st-pill">{{ t("规则集 {count}", { count: localStats.providers }) }}</el-tag>
          </div>
        </header>

        <div class="st-rule-builder">
          <div class="st-rule-builder-grid">
            <div>
              <label class="st-label">{{ t("规则类型") }}</label>
              <UiSelect v-model="builder.type" :options="RULE_TYPES.map((item) => ({ value: item, label: item }))" :aria-label="t('规则类型')" />
            </div>
            <div v-if="builderNeedsPayload">
              <label class="st-label">{{ t("匹配内容") }}</label>
              <el-input
                v-model="builder.payload"
                class="mono"
                :placeholder="builder.type === 'RULE-SET' ? t('规则集名称') : t('例如 example.com 或 10.0.0.0/8')"
                :aria-label="t('匹配内容')"
                spellcheck="false"
                @keyup.enter="addBuilderRule"
              />
            </div>
            <div>
              <label class="st-label">{{ t("策略 / 策略组") }}</label>
              <el-select
                v-model="builder.target"
                class="st-el-select w-full"
                filterable
                allow-create
                default-first-option
                :placeholder="t('选择或输入策略组名称')"
                :aria-label="t('策略或策略组')"
              >
                <el-option v-for="target in builderTargets" :key="target" :label="target" :value="target" />
              </el-select>
            </div>
            <div class="flex items-end">
              <UiButton variant="primary" size="sm" class="w-full justify-center" @click="addBuilderRule">
                <Plus class="h-3.5 w-3.5" />
                {{ t("添加规则") }}
              </UiButton>
            </div>
          </div>
          <div class="mt-2 flex flex-wrap items-center gap-3">
            <label v-if="builderSupportsNoResolve" class="flex cursor-pointer items-center gap-1.5 text-xs text-ink-2">
              <input v-model="builder.noResolve" type="checkbox" class="h-4 w-4 accent-[var(--st-brand)]" />
              {{ t("附加 no-resolve（不解析域名）") }}
            </label>
            <p v-if="builder.type === 'RULE-SET'" class="text-[11.5px] text-ink-3">
              <template v-if="providerNames.length > 0">
                {{ t("可用规则集：{names}", { names: providerNames.join("、") }) }}
              </template>
              <template v-else>{{ t("尚未添加规则集引用，请先在上方添加。") }}</template>
            </p>
            <p v-else class="text-[11.5px] text-ink-3">
              {{ t("通过构建器添加的非兜底规则会自动插入到最后的 MATCH/FINAL 之前。") }}
            </p>
          </div>
        </div>

        <div class="st-rules-editor">
          <pre ref="rulesGutterRef" class="st-rules-gutter" aria-hidden="true">{{ lineNumbers }}</pre>
          <textarea
            ref="rulesTextareaRef"
            v-model="editor.rulesText"
            class="st-rules-input"
            spellcheck="false"
            wrap="off"
            :aria-label="t('分流规则')"
            :placeholder="t('每行一条规则，例如 DOMAIN-SUFFIX,example.com,🚀 节点选择')"
            @scroll="syncRulesScroll"
          ></textarea>
        </div>
        <p class="st-hint">
          {{ t("支持 DOMAIN / DOMAIN-SUFFIX / DOMAIN-KEYWORD / DOMAIN-WILDCARD / IP-CIDR / IP-CIDR6 / GEOIP / GEOSITE / RULE-SET / MATCH 等常见类型；其它类型会原样保留并给出提示。") }}
        </p>

        <div v-if="validation" class="st-rule-validation" :class="{ 'is-valid': validation.valid && validation.warnings.length === 0 }">
          <div class="flex flex-wrap items-center gap-2">
            <CheckCircle2 v-if="validation.valid" class="h-4 w-4 shrink-0 text-ok" />
            <CircleAlert v-else class="h-4 w-4 shrink-0 text-danger" />
            <span class="text-xs font-semibold text-ink">
              {{ validation.valid ? t("规则校验通过") : t("规则校验未通过（{count} 个错误）", { count: validation.errors.length }) }}
            </span>
            <span v-if="validation.matchPolicy" class="text-[11.5px] text-ink-3">
              {{ t("兜底策略：{target}", { target: validation.matchPolicy }) }}
            </span>
            <span v-if="validation.warnings.length > 0" class="text-[11.5px] text-warn">
              {{ t("{count} 条提示", { count: validation.warnings.length }) }}
            </span>
            <span v-if="validationStale" class="st-rule-stale">{{ t("内容已修改，以下为上次校验结果") }}</span>
          </div>
          <ul v-if="validation.errors.length > 0" class="st-rule-issue-list">
            <li v-for="(issue, index) in validation.errors" :key="`error-${index}`" class="is-error">
              <span>{{ issue.message }}</span>
            </li>
          </ul>
          <ul v-if="validation.warnings.length > 0" class="st-rule-issue-list">
            <li v-for="(issue, index) in validation.warnings" :key="`warn-${index}`" class="is-warning">
              <span>{{ issue.message }}</span>
            </li>
          </ul>
        </div>
      </section>

      <section class="st-card p-4">
        <header class="mb-3 flex items-center gap-2">
          <span class="st-head-icon st-head-icon--amber"><Play class="h-3.5 w-3.5" /></span>
          <div>
            <h3 class="st-settings-block-title">{{ t("命中测试") }}</h3>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("输入域名或 IP，按当前草稿顺序模拟命中结果，不会保存或发布。") }}</p>
          </div>
        </header>
        <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
          <el-input
            v-model="testValue"
            class="mono min-w-0 flex-1"
            placeholder="example.com / 203.0.113.9"
            :aria-label="t('测试域名或 IP')"
            @keyup.enter="runRuleTest"
          />
          <UiButton variant="primary" size="sm" class="shrink-0" :loading="testing" @click="runRuleTest">
            <Play v-if="!testing" class="h-3.5 w-3.5" />
            {{ t("测试命中") }}
          </UiButton>
        </div>
        <p class="st-hint">
          {{ t("离线测试支持 DOMAIN、DOMAIN-SUFFIX、DOMAIN-KEYWORD、DOMAIN-WILDCARD 与 IP-CIDR；GEOIP、GEOSITE、RULE-SET、IP-ASN、端口 / 进程及逻辑规则会跳过，不计入命中。") }}
        </p>
        <p v-if="testError" class="st-field-error" role="alert">{{ testError }}</p>
        <div v-else-if="testResult" class="st-rule-test-result">
          <template v-if="testResult.matched">
            <div class="flex flex-wrap items-center gap-2">
              <el-tag class="st-pill st-pill--ok">{{ t("命中第 {line} 行", { line: testResult.matched.lineNumber }) }}</el-tag>
              <span class="text-xs text-ink-2">{{ t("策略：{target}", { target: testResult.matched.target }) }}</span>
              <span class="text-[11.5px] text-ink-3">
                {{ t("已检查 {checked} 条，跳过 {skipped} 条", { checked: testResult.checked, skipped: testResult.skipped }) }}
              </span>
            </div>
            <code class="mt-2 block break-all rounded-field border border-line bg-surface px-2.5 py-2 text-[11.5px] text-ink">{{ testResult.matched.line }}</code>
          </template>
          <template v-else>
            <div class="flex flex-wrap items-center gap-2">
              <el-tag class="st-pill st-pill--warn">{{ t("未命中任何规则") }}</el-tag>
              <span class="text-[11.5px] text-ink-3">
                {{ t("已检查 {checked} 条，跳过 {skipped} 条", { checked: testResult.checked, skipped: testResult.skipped }) }}
              </span>
            </div>
          </template>
        </div>
      </section>

      <section class="st-card p-4">
        <header class="mb-3 flex flex-wrap items-start justify-between gap-2">
          <div class="flex min-w-0 items-start gap-2">
            <span class="st-head-icon st-head-icon--rose"><Rocket class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h3 class="st-settings-block-title">{{ t("发布与导出") }}</h3>
              <p class="st-hint !mb-0 !mt-0.5">
                {{ t("发布后生成只读快照；后续修改草稿不会影响公网地址，需再次点击「更新发布」。") }}
              </p>
            </div>
          </div>
          <el-tag class="st-pill st-pill--dot" :class="statusClass">{{ statusText }}</el-tag>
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

    </template>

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
.st-rule-editor :deep(.st-btn) {
  min-height: 34px;
}

.st-rule-builder {
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-rule-builder-grid {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 10px;
}

.st-rule-builder-grid > div {
  flex: 1 1 170px;
  min-width: 0;
}

.st-rule-builder-grid > div:last-child {
  flex: 0 0 auto;
}

.st-rules-editor {
  display: flex;
  height: 340px;
  min-height: 200px;
  margin-top: 12px;
  overflow: hidden;
  resize: vertical;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}

.st-rules-gutter,
.st-rules-input {
  margin: 0;
  font-family: "JetBrains Mono Variable", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  line-height: 1.65;
  white-space: pre;
  tab-size: 2;
}

.st-rules-gutter {
  flex: 0 0 auto;
  min-width: 42px;
  padding: 10px 8px;
  overflow: hidden;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  text-align: right;
  user-select: none;
}

.st-rules-input {
  flex: 1 1 auto;
  width: 100%;
  min-width: 0;
  padding: 10px 12px;
  overflow: auto;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--st-ink);
  resize: none;
}

.st-rules-input:focus-visible {
  box-shadow: inset 0 0 0 2px var(--st-brand);
}

.st-rule-validation {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 12px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-rule-validation.is-valid {
  border-color: var(--st-ok, #16a34a);
}

.st-rule-stale {
  margin-left: auto;
  color: var(--st-warn, #d97706);
  font-size: 11px;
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

.st-rule-issue-list li.is-warning {
  color: var(--st-warn, #d97706);
}

.st-rule-issue-line {
  flex: 0 0 auto;
  font-weight: 600;
  white-space: nowrap;
}

.st-rule-test-result {
  margin-top: 10px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-rule-link-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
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

  .st-rule-builder-grid > div,
  .st-rule-builder-grid > div:last-child {
    flex: 1 1 100%;
  }

  .st-rules-editor {
    height: 300px;
  }

  .st-rule-link-row {
    flex-direction: column;
  }
}
</style>
