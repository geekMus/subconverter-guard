<script setup lang="ts">
import { t } from "@shared/i18n";
import { stableSerialize } from "../composables/useDraft";
import type {
  DynamicRule,
  InspectionSummary,
  RegionGroupTemplateProfile,
  RuleDetail,
  RuleDraftInput,
  RuleGroupSpec,
  RuleIssue,
  RuleParseResponse,
  RulePostprocessProfile,
  RulePreview,
  RuleSourceInfo,
  RuleSourceOption,
  RuleSpec,
  RuleStats,
  RuleSummary,
  RuleValidation,
} from "@shared/types";
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  CheckCircle2,
  CircleAlert,
  Copy,
  Eye,
  FileText,
  FlaskConical,
  Globe,
  ListFilter,
  Lock,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  ScanSearch,
  Search,
  Send,
  ShieldCheck,
  Sparkles,
  Trash2,
  TriangleAlert,
  X,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import { planGroupRemoval, type GroupRemovalStrategy } from "../ruleGroups";
import RulePolicyEditor from "./RulePolicyEditor.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import TabPanelTransition from "./ui/TabPanelTransition.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import {
  groupMemberLabel,
  ruleFieldLabel,
  ruleIssueText,
  ruleStatusLabel,
} from "../ruleCenterUi";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openInspect: [ruleId: string];
  openPublic: [];
}>();

interface RuleDraft {
  id: string;
  name: string;
  description: string;
  status: string;
  source: RuleSourceInfo;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
  createdAt: number;
  updatedAt: number;
  publishedAt?: number | null;
}

type WorkspaceTab = "content" | "policy" | "validate" | "preview";
type ViewMode = "library" | "workspace";

const view = ref<ViewMode>("library");

// ---------------------------------------------------------------------------
// Library list
// ---------------------------------------------------------------------------

const rules = ref<RuleSummary[]>([]);
const loadingRules = ref(true);
const rulesLoaded = ref(false);
const rulesError = ref("");
const ruleQuery = ref("");
const ruleFilter = ref<"all" | "published" | "draft">("all");
const defaultRuleGroup = ref("");

const libraryStats = computed(() => {
  const published = rules.value.filter((rule) => rule.status === "published").length;
  const draft = rules.value.filter((rule) => rule.status !== "published").length;
  const exposed = rules.value.filter((rule) => rule.publicGroups.length > 0).length;
  return { total: rules.value.length, published, draft, exposed };
});

const filteredRules = computed(() => {
  const query = ruleQuery.value.trim().toLowerCase();
  return rules.value.filter((rule) => {
    if (ruleFilter.value !== "all" && rule.status !== ruleFilter.value) return false;
    if (!query) return true;
    const haystack = [rule.name, rule.description, rule.source.label, rule.source.group, rule.source.url]
      .join(" ")
      .toLowerCase();
    return haystack.includes(query);
  });
});

async function loadRules() {
  loadingRules.value = true;
  rulesError.value = "";
  try {
    const result = await api.rules();
    rules.value = Array.isArray(result.rules) ? result.rules : [];
    rulesLoaded.value = true;
  } catch (err) {
    rulesError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    loadingRules.value = false;
  }
}

async function loadDefaultGroup() {
  if (defaultRuleGroup.value) return;
  try {
    const result = await api.ruleSources();
    if (result.defaultGroup) defaultRuleGroup.value = result.defaultGroup;
  } catch {
    // Keep the first public group as a fallback when the source list is unavailable.
  }
}

function statusBadgeClass(status: string): string {
  return status === "published" ? "st-rule-badge--ok" : "st-rule-badge--draft";
}

async function copyText(text: string) {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall through to legacy copy.
  }
  try {
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.style.position = "fixed";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

async function copyRuleUrl(rule: RuleSummary) {
  const ok = await copyText(rule.publicUrl);
  emit(
    "notify",
    ok ? t("已复制规则地址") : t("复制失败，请手动复制"),
    ok ? "ok" : "err",
  );
}

// ---------------------------------------------------------------------------
// Source picker
// ---------------------------------------------------------------------------

const sourceDialogOpen = ref(false);
const sources = ref<RuleSourceOption[]>([]);
const sourcesLoading = ref(false);
const sourcesError = ref("");
const sourceError = ref("");
const sourceSearch = ref("");
const sourceUrlInput = ref("");
const parsingKey = ref("");

function sourceKey(source: RuleSourceOption): string {
  return `remote:${source.url}`;
}

const filteredSources = computed(() => {
  const query = sourceSearch.value.trim().toLowerCase();
  if (!query) return sources.value;
  return sources.value.filter((source) =>
    [source.label, source.group, source.url]
      .join(" ")
      .toLowerCase()
      .includes(query),
  );
});

async function loadSources() {
  sourcesLoading.value = true;
  sourcesError.value = "";
  try {
    const result = await api.ruleSources();
    sources.value = Array.isArray(result.sources) ? result.sources : [];
    if (result.defaultGroup) defaultRuleGroup.value = result.defaultGroup;
  } catch (err) {
    sourcesError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    sourcesLoading.value = false;
  }
}

function openSourcePicker() {
  sourceDialogOpen.value = true;
  sourceError.value = "";
  sourceSearch.value = "";
  sourceUrlInput.value = "";
  void loadSources();
}

async function startFromSource(source: RuleSourceOption) {
  if (parsingKey.value) return;
  parsingKey.value = sourceKey(source);
  sourceError.value = "";
  try {
    const response = await api.parseRuleSource({
      kind: source.kind,
      label: source.label,
      group: source.group,
      url: source.url,
    });
    enterNewDraft(response);
    sourceDialogOpen.value = false;
  } catch (err) {
    sourceError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    parsingKey.value = "";
  }
}

async function startFromUrl() {
  if (parsingKey.value) return;
  const url = sourceUrlInput.value.trim();
  if (!url) {
    sourceError.value = t("请填写来源规则地址");
    return;
  }
  parsingKey.value = `url:${url}`;
  sourceError.value = "";
  try {
    const response = await api.parseRuleSource({ kind: "remote", url });
    enterNewDraft(response);
    sourceDialogOpen.value = false;
    sourceUrlInput.value = "";
  } catch (err) {
    sourceError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    parsingKey.value = "";
  }
}

// ---------------------------------------------------------------------------
// Workspace state
// ---------------------------------------------------------------------------

const workspaceTab = ref<WorkspaceTab>("content");
const readOnlyMode = ref(false);
const draft = ref<RuleDraft>(emptyDraft());
const baselineDraft = ref<string>("");
const savedSignature = ref("");
const draftValidatedOnOpen = ref<RuleValidation | null>(null);
const groupRemovalOpen = ref(false);
const pendingGroupRemoval = ref<RuleGroupSpec | null>(null);
const groupRemovalStrategy = ref<GroupRemovalStrategy>("retarget");

function emptyDraft(): RuleDraft {
  return {
    id: "",
    name: "",
    description: "",
    status: "draft",
    source: { kind: "manual", label: "", group: "", url: "" },
    spec: { entries: [], groups: [], options: { enableRuleGenerator: true, overwriteOriginalRules: true, clashRuleBase: "", extraLines: [] } },
    profile: {
      baseSource: "builtin",
      upstreamUrl: "",
      regionNamingFormat: "",
      regionFallbackName: "",
      regionFallbackEnabled: true,
      regionPruneUnused: true,
      regionGroupTemplate: { type: "url-test", url: "http://www.gstatic.com/generate_204", interval: 300, timeout: null, tolerance: 50 },
      regionSelectors: { all: [], regions: [], append: [], keep: [], none: [], preferred: {} },
      regionAliases: [],
      extraRules: [],
      removedGroups: [],
    },
    createdAt: 0,
    updatedAt: 0,
    publishedAt: null,
  };
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function detailToDraft(detail: DynamicRule | RuleDetail): RuleDraft {
  return clone({
    id: detail.id,
    name: detail.name,
    description: detail.description,
    status: detail.status,
    source: detail.source,
    spec: detail.spec,
    profile: detail.profile,
    createdAt: detail.createdAt,
    updatedAt: detail.updatedAt,
    publishedAt: detail.publishedAt ?? null,
  });
}

function draftPayload(): RuleDraftInput {
  const current = draft.value;
  return {
    name: current.name.trim(),
    description: current.description.trim(),
    source: clone(current.source),
    spec: clone(current.spec),
    profile: clone(current.profile),
  };
}

const currentRuleId = computed(() => draft.value.id || "");
const isPublished = computed(() => draft.value.status === "published");
const publicGroups = ref<string[]>([]);
const publicUrl = ref("");

const groupRemovalPlan = computed(() =>
  pendingGroupRemoval.value
    ? planGroupRemoval(draft.value.spec, [pendingGroupRemoval.value.name], groupRemovalStrategy.value)
    : null,
);
const groupRemovalOptions = computed<
  Array<{ value: GroupRemovalStrategy; label: string; description: string }>
>(() => [
  {
    value: "retarget",
    label: t("保留分流（推荐）"),
    description: t("把引用该组的规则指向原组首个可引用成员；找不到时使用 DIRECT。"),
  },
  {
    value: "direct",
    label: t("改为 DIRECT"),
    description: t("保留规则主体，但目标统一改为 DIRECT。"),
  },
  {
    value: "delete",
    label: t("一并删除规则"),
    description: t("删除引用该组的普通规则；FINAL / MATCH 仍保留并指向回退目标。"),
  },
]);

const currentSignature = computed(() => stableSerialize(draft.value));
const workspaceDirty = computed(
  () =>
    view.value === "workspace" &&
    !readOnlyMode.value &&
    currentSignature.value !== savedSignature.value,
);

function applyBaseline() {
  const current = draft.value;
  baselineDraft.value = stableSerialize(current);
  savedSignature.value = currentSignature.value;
}

function setDetail(detail: RuleDetail) {
  draft.value = detailToDraft(detail);
  publicGroups.value = [...(detail.publicGroups ?? [])];
  publicUrl.value = detail.publicUrl ?? "";
  applyBaseline();
}

function enterNewDraft(response: RuleParseResponse) {
  draft.value = {
    id: "",
    name: response.source.label || t("未命名规则"),
    description: "",
    status: "draft",
    source: clone(response.source),
    spec: clone(response.spec),
    profile: clone(response.profile),
    createdAt: Date.now(),
    updatedAt: Date.now(),
    publishedAt: null,
  };
  baselineDraft.value = "";
  savedSignature.value = "";
  publicGroups.value = [];
  publicUrl.value = "";
  readOnlyMode.value = false;
  workspaceTab.value = "content";
  draftValidatedOnOpen.value = response.validation;
  validation.value = response.validation;
  preview.value = null;
  routeTestInput.value = "";
  validationError.value = "";
  previewError.value = "";
  view.value = "workspace";
}

async function openRule(rule: RuleSummary, readOnly: boolean) {
  rulesError.value = "";
  try {
    const detail = await api.ruleDetail(rule.id);
    draft.value = detailToDraft(detail);
    publicGroups.value = [...(detail.publicGroups ?? [])];
    publicUrl.value = detail.publicUrl ?? "";
    applyBaseline();
    readOnlyMode.value = readOnly;
    workspaceTab.value = "content";
    validation.value = null;
    preview.value = null;
    routeTestInput.value = "";
    validationError.value = "";
    previewError.value = "";
    view.value = "workspace";
    void runValidate();
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
  }
}

async function openRuleForPublish(rule: RuleSummary) {
  await openRule(rule, false);
  await openPublishDialog();
}

const targetOptions = computed(() => {
  const values: string[] = [];
  const add = (value: string) => {
    const trimmed = value.trim();
    if (trimmed && !values.includes(trimmed)) values.push(trimmed);
  };
  for (const group of draft.value.spec.groups) add(group.name);
  add("DIRECT");
  add("REJECT");
  add("REJECT-DROP");
  add(draft.value.profile.regionFallbackName);
  for (const entry of draft.value.spec.entries) add(entry.target);
  return values.map((value) => ({ value, label: value }));
});

// ---------------------------------------------------------------------------
// Validation and preview
// ---------------------------------------------------------------------------

const validation = ref<RuleValidation | null>(null);
const validating = ref(false);
const validationError = ref("");
let validateSeq = 0;
let validateTimer: ReturnType<typeof setTimeout> | null = null;
let previewTimer: ReturnType<typeof setTimeout> | null = null;

const preview = ref<RulePreview | null>(null);
const previewLoading = ref(false);
const previewError = ref("");
const routeTesting = ref(false);
const routeTestInput = ref("");
let previewSeq = 0;

const issues = computed<RuleIssue[]>(() => validation.value?.issues ?? []);
const errorIssues = computed(() => issues.value.filter((issue) => issue.severity === "error"));
const warningIssues = computed(() => issues.value.filter((issue) => issue.severity === "warning"));
const errorCount = computed(() => errorIssues.value.length);
const warningCount = computed(() => warningIssues.value.length);

function issuesForEntry(entryId: string): RuleIssue[] {
  return issues.value.filter(
    (issue) => issue.entryId === entryId && (issue.severity === "error" || issue.severity === "warning"),
  );
}

function firstEntryIssue(entryId: string): string {
  const issue = issuesForEntry(entryId)[0];
  return issue ? ruleIssueText(issue) : "";
}

async function runValidate() {
  if (view.value !== "workspace") return;
  const seq = ++validateSeq;
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name: draft.value.name,
      spec: clone(draft.value.spec),
      profile: clone(draft.value.profile),
    });
    if (seq !== validateSeq) return;
    validation.value = result;
  } catch (err) {
    if (seq !== validateSeq) return;
    validationError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    if (seq === validateSeq) validating.value = false;
  }
}

function scheduleValidate(delay = 350) {
  if (view.value !== "workspace") return;
  if (validateTimer) clearTimeout(validateTimer);
  validateTimer = setTimeout(() => {
    validateTimer = null;
    void runValidate();
  }, delay);
}

async function fetchPreview(options: { routeTest?: boolean } = {}) {
  if (view.value !== "workspace") return;
  const seq = ++previewSeq;
  if (options.routeTest) routeTesting.value = true;
  else previewLoading.value = true;
  previewError.value = "";
  try {
    const result = await api.previewRule({
      name: draft.value.name,
      spec: clone(draft.value.spec),
      profile: clone(draft.value.profile),
      routeTest: routeTestInput.value.trim() || undefined,
    });
    if (seq !== previewSeq) return;
    preview.value = result;
    if (result.validation) validation.value = result.validation;
  } catch (err) {
    if (seq !== previewSeq) return;
    previewError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    if (seq === previewSeq) {
      previewLoading.value = false;
      routeTesting.value = false;
    }
  }
}

function schedulePreview(delay = 350) {
  if (view.value !== "workspace" || workspaceTab.value !== "preview") return;
  if (previewTimer) clearTimeout(previewTimer);
  previewTimer = setTimeout(() => {
    previewTimer = null;
    void fetchPreview();
  }, delay);
}

function runRouteTest() {
  if (routeTesting.value) return;
  void fetchPreview({ routeTest: true });
}

function selectRouteExample(value: string) {
  routeTestInput.value = value;
  runRouteTest();
}

watch(
  draft,
  () => {
    if (view.value !== "workspace") return;
    draftValidatedOnOpen.value = null;
    scheduleValidate();
    if (workspaceTab.value === "preview") schedulePreview();
  },
  { deep: true },
);

watch(workspaceTab, (tab) => {
  if (view.value !== "workspace") return;
  if (tab === "validate") void runValidate();
  if (tab === "preview") void fetchPreview();
});

function openValidateTab() {
  workspaceTab.value = "validate";
}

function openPreviewTab() {
  workspaceTab.value = "preview";
}

// ---------------------------------------------------------------------------
// Static rule entries editing
// ---------------------------------------------------------------------------

function markEdited() {
  if (readOnlyMode.value) return;
}

function addEntry(kind: "inline" | "url") {
  if (readOnlyMode.value) return;
  const entries = draft.value.spec.entries;
  const fallbackTarget =
    draft.value.spec.groups.find((group) => group.name.trim())?.name.trim() || "DIRECT";
  const entry = {
    id: `custom-${Date.now().toString(36)}`,
    target: fallbackTarget,
    value: "",
    kind,
    enabled: true,
  };
  const finalIndex = entries.findIndex(
    (item) => item.kind === "inline" && /^(final|match)$/i.test(item.value.trim()),
  );
  if (finalIndex >= 0) entries.splice(finalIndex, 0, entry);
  else entries.push(entry);
  markEdited();
}

function removeEntry(index: number) {
  if (readOnlyMode.value) return;
  draft.value.spec.entries.splice(index, 1);
}

function requestRemoveGroup(group: RuleGroupSpec) {
  if (readOnlyMode.value) return;
  pendingGroupRemoval.value = group;
  groupRemovalStrategy.value = "retarget";
  groupRemovalOpen.value = true;
}

function closeGroupRemoval() {
  groupRemovalOpen.value = false;
  pendingGroupRemoval.value = null;
}

function confirmGroupRemoval() {
  const group = pendingGroupRemoval.value;
  if (!group) return;
  const plan = planGroupRemoval(
    draft.value.spec,
    [group.name],
    groupRemovalStrategy.value,
  );
  draft.value.spec = plan.spec;
  const entries = plan.impact.entriesRetargeted + plan.impact.entriesRemoved;
  emit(
    "notify",
    t("已删除策略组「{name}」：调整 {entries} 条规则，清理 {members} 处成员引用", {
      name: group.name,
      entries,
      members: plan.impact.membersRemoved,
    }),
    "ok",
  );
  closeGroupRemoval();
}

function moveEntry(index: number, delta: number) {
  if (readOnlyMode.value) return;
  const entries = draft.value.spec.entries;
  const target = index + delta;
  if (target < 0 || target >= entries.length) return;
  const current = entries[index];
  const other = entries[target];
  if (!current || !other) return;
  entries[index] = other;
  entries[target] = current;
}

function onEntryValueInput(index: number, value: string) {
  const entry = draft.value.spec.entries[index];
  if (entry) entry.value = value;
}

function onEntryTargetChange(index: number, value: string) {
  const entry = draft.value.spec.entries[index];
  if (entry) entry.target = value;
}

function entryKindLabel(kind: string): string {
  return kind === "url" ? t("规则集") : t("内联规则");
}

// ---------------------------------------------------------------------------
// Preview derived display
// ---------------------------------------------------------------------------

const showAllPreviewGroups = ref(false);
const previewGroupsVisible = computed<RuleGroupSpec[]>(() => {
  const groups = preview.value?.groups ?? [];
  return showAllPreviewGroups.value ? groups : groups.slice(0, 8);
});

const previewRuleRows = computed(() => {
  if (!preview.value) return [] as Array<{
    key: string;
    kind: string;
    target: string;
    value: string;
    isFinal: boolean;
  }>;
  const rows: Array<{ key: string; kind: string; target: string; value: string; isFinal: boolean }> = [];
  const entries = preview.value.entries.filter((entry) => entry.enabled);
  const extras = preview.value.extraRules.map((rule, index) => {
    const parts = rule.split(",").map((part) => part.trim());
    const target = parts.length >= 3 ? parts[2] ?? "" : "";
    return {
      key: `extra-${index}`,
      kind: "extra",
      target,
      value: rule,
      isFinal: false,
    };
  });
  const finalEntry = entries.find((entry) => entry.kind === "inline" && entry.isFinal);
  for (const entry of entries) {
    if (finalEntry && entry.id === finalEntry.id) {
      rows.push(...extras);
      rows.push({
        key: entry.id,
        kind: entry.kind,
        target: entry.target,
        value: entry.value,
        isFinal: true,
      });
    } else {
      rows.push({
        key: entry.id,
        kind: entry.kind,
        target: entry.target,
        value: entry.value,
        isFinal: entry.isFinal,
      });
    }
  }
  if (!finalEntry && extras.length) rows.push(...extras);
  return rows;
});

const previewRulesVisible = computed(() => previewRuleRows.value.slice(0, 120));

const routeKindLabel = computed(() => {
  const kind = preview.value?.routeTest?.kind;
  switch (kind) {
    case "inline":
      return t("内联规则");
    case "extra":
      return t("动态追加规则");
    case "final":
      return t("兜底规则");
    default:
      return "";
  }
});

const renderedIniOpen = ref(false);

async function copyRenderedIni() {
  if (!preview.value) return;
  const ok = await copyText(preview.value.renderedIni);
  emit("notify", ok ? t("已复制渲染结果") : t("复制失败，请手动复制"), ok ? "ok" : "err");
}

// ---------------------------------------------------------------------------
// Read-only / dirty guards & navigation
// ---------------------------------------------------------------------------

const confirmOpen = ref(false);
const confirmTitle = ref("");
const confirmMessage = ref("");
const confirmLabel = ref("");
const confirmTone = ref<"danger" | "primary">("danger");
const confirmLoading = ref(false);
let confirmAction: (() => void | Promise<void>) | null = null;

function askConfirm(
  title: string,
  message: string,
  label: string,
  action: () => void | Promise<void>,
  tone: "danger" | "primary" = "danger",
) {
  confirmTitle.value = title;
  confirmMessage.value = message;
  confirmLabel.value = label;
  confirmTone.value = tone;
  confirmAction = action;
  confirmOpen.value = true;
}

async function onConfirm() {
  if (confirmLoading.value) return;
  const action = confirmAction;
  confirmOpen.value = false;
  confirmAction = null;
  if (!action) return;
  confirmLoading.value = true;
  try {
    await action();
  } finally {
    confirmLoading.value = false;
  }
}

function requestBackToLibrary() {
  if (workspaceDirty.value) {
    askConfirm(
      t("放弃未保存的修改？"),
      t("当前规则有尚未保存的修改，返回规则库后会丢失。"),
      t("放弃并返回"),
      () => {
        view.value = "library";
        validation.value = null;
        preview.value = null;
      },
    );
    return;
  }
  view.value = "library";
  validation.value = null;
  preview.value = null;
}

function enterReadOnly() {
  if (workspaceDirty.value) return;
  readOnlyMode.value = true;
  workspaceTab.value = "content";
}

function enterEditMode() {
  readOnlyMode.value = false;
}

function revertDraft() {
  if (readOnlyMode.value) return;
  if (!currentRuleId.value) {
    requestBackToLibrary();
    return;
  }
  if (!baselineDraft.value) return;
  draft.value = JSON.parse(baselineDraft.value) as RuleDraft;
  validation.value = null;
  preview.value = null;
  emit("notify", t("已放弃未保存的更改"), "ok");
  void runValidate();
}

// ---------------------------------------------------------------------------
// Save / publish / rule config
// ---------------------------------------------------------------------------

const savingDraft = ref(false);
const savingError = ref("");

async function saveDraft(): Promise<RuleDetail | null> {
  if (savingDraft.value || readOnlyMode.value) return null;
  if (!draft.value.name.trim()) {
    errorsName.value = t("请填写规则名称");
    workspaceTab.value = "content";
    return null;
  }
  errorsName.value = "";
  savingDraft.value = true;
  savingError.value = "";
  try {
    const payload = draftPayload();
    const detail = currentRuleId.value
      ? await api.updateRule(currentRuleId.value, payload)
      : await api.createRule(payload);
    setDetail(detail);
    emit("notify", currentRuleId.value === detail.id && !isPublished.value ? t("草稿已保存") : t("规则已保存"), "ok");
    void loadRules();
    return detail;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    savingError.value = message;
    emit("notify", message, "err");
    return null;
  } finally {
    savingDraft.value = false;
  }
}

const errorsName = ref("");

const publishDialogOpen = ref(false);
const publishError = ref("");
const publishing = ref(false);
const publishForm = reactive({
  name: "",
  description: "",
  group: "",
  customGroup: "",
  addToPublicConfig: true,
});
const publicGroupNames = ref<string[]>([]);
const publicGroupCustomValue = "__custom__";

const publicGroupOptions = computed(() => {
  const names = [...publicGroupNames.value];
  const defaultGroup = defaultRuleGroup.value;
  if (defaultGroup && !names.includes(defaultGroup)) names.unshift(defaultGroup);
  return [
    ...names.map((name) => ({ value: name, label: name })),
    { value: publicGroupCustomValue, label: t("自定义分组…") },
  ];
});

async function loadPublicGroups() {
  try {
    const settings = await api.getSettings();
    const names: string[] = [];
    for (const item of settings.remoteConfigs ?? []) {
      const group = item.group.trim();
      if (group && !names.includes(group)) names.push(group);
    }
    publicGroupNames.value = names;
    if (!defaultRuleGroup.value && settings.dynamicRules) {
      // default group comes from sources API; keep current value if unavailable
    }
  } catch {
    // keep existing options
  }
}

async function openPublishDialog() {
  publishError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const existingGroup = publicGroups.value[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
  publishForm.name = draft.value.name;
  publishForm.description = draft.value.description;
  publishForm.group = existingGroup || publicGroupCustomValue;
  publishForm.customGroup = "";
  publishForm.addToPublicConfig = true;
  publishDialogOpen.value = true;
}

function resolvedPublishGroup(): string {
  return publishForm.group === publicGroupCustomValue
    ? publishForm.customGroup.trim()
    : publishForm.group.trim();
}

async function submitPublish() {
  if (publishing.value) return;
  publishError.value = "";
  const name = publishForm.name.trim();
  if (!name) {
    publishError.value = t("请填写规则名称");
    return;
  }
  const group = resolvedPublishGroup();
  if (publishForm.addToPublicConfig && !group) {
    publishError.value = t("请选择或填写规则配置分组");
    return;
  }
  const latest = await runValidationBlocking(name);
  if (!latest.ok) {
    publishError.value = t("规则校验未通过，请先修复错误");
    workspaceTab.value = "validate";
    return;
  }
  publishing.value = true;
  try {
    const payload = draftPayload();
    payload.name = name;
    payload.description = publishForm.description.trim();
    let id = currentRuleId.value;
    if (id) {
      await api.updateRule(id, payload);
    } else {
      const created = await api.createRule(payload);
      id = created.id;
      draft.value.id = created.id;
      draft.value.createdAt = created.createdAt;
    }
    const published = await api.publishRule(id, {
      group: publishForm.addToPublicConfig ? group : undefined,
      addToPublicConfig: publishForm.addToPublicConfig,
    });
    setDetail(published);
    publishDialogOpen.value = false;
    emit(
      "notify",
      publishForm.addToPublicConfig
        ? t("规则已发布并加入规则配置")
        : t("规则已发布"),
      "ok",
    );
    void loadRules();
  } catch (err) {
    publishError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    publishing.value = false;
  }
}

async function runValidationBlocking(nameOverride?: string): Promise<RuleValidation> {
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name: nameOverride ?? draft.value.name,
      spec: clone(draft.value.spec),
      profile: clone(draft.value.profile),
    });
    validation.value = result;
    return result;
  } catch (err) {
    validationError.value = err instanceof Error ? err.message : t("未知错误");
    return { ok: false, issues: [], stats: draftStatsFallback() };
  } finally {
    validating.value = false;
  }
}

function draftStatsFallback(): RuleStats {
  const entries = draft.value.spec.entries;
  const enabled = entries.filter((entry) => entry.enabled);
  return {
    entryCount: entries.length,
    enabledEntries: enabled.length,
    urlEntries: enabled.filter((entry) => entry.kind === "url").length,
    inlineEntries: enabled.filter((entry) => entry.kind !== "url").length,
    groupCount: draft.value.spec.groups.length,
    extraRules: draft.value.profile.extraRules.length,
  };
}

const publicDialogOpen = ref(false);
const publicError = ref("");
const publicSaving = ref(false);
const publicForm = reactive({ group: "", customGroup: "" });

const publicDialogOptions = computed(() => publicGroupOptions.value);

async function openPublicDialog() {
  if (!currentRuleId.value || !isPublished.value) return;
  publicError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const current =
    publicGroups.value[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
  publicForm.group = current || publicGroupCustomValue;
  publicForm.customGroup = "";
  publicDialogOpen.value = true;
}

function resolvedPublicGroup(): string {
  return publicForm.group === publicGroupCustomValue
    ? publicForm.customGroup.trim()
    : publicForm.group.trim();
}

async function savePublicConfig() {
  if (publicSaving.value || !currentRuleId.value) return;
  publicError.value = "";
  const group = resolvedPublicGroup();
  if (!group) {
    publicError.value = t("请选择或填写规则配置分组");
    return;
  }
  publicSaving.value = true;
  try {
    const detail = await api.addRulePublicConfig(currentRuleId.value, { group });
    setDetail(detail);
    publicDialogOpen.value = false;
    emit("notify", t("已更新规则配置分组"), "ok");
    void loadRules();
  } catch (err) {
    publicError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    publicSaving.value = false;
  }
}

async function removeFromPublicConfig() {
  if (publicSaving.value || !currentRuleId.value) return;
  publicError.value = "";
  publicSaving.value = true;
  try {
    await api.removeRulePublicConfig(currentRuleId.value);
    publicGroups.value = [];
    publicDialogOpen.value = false;
    emit("notify", t("已从规则配置移除"), "ok");
    void loadRules();
  } catch (err) {
    publicError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    publicSaving.value = false;
  }
}

const PRESET_RULE_ID = "subgate-default";
const restoringPreset = ref(false);

function requestRestorePreset() {
  if (restoringPreset.value) return;
  askConfirm(
    t("恢复预设规则？"),
    t("将按内置模板重置「CM 动态增强规则」的内容，并重新加入规则配置；你对这条规则的修改会被覆盖。"),
    t("恢复预设规则"),
    async () => {
      restoringPreset.value = true;
      try {
        await api.restorePresetRule();
        emit("notify", t("预设规则已恢复"), "ok");
        await loadRules();
      } catch (err) {
        emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
      } finally {
        restoringPreset.value = false;
      }
    },
    "primary",
  );
}

function requestDeleteRule(rule: RuleSummary) {
  askConfirm(
    t("删除规则？"),
    rule.id === PRESET_RULE_ID
      ? t("删除「{name}」后，关联的规则配置项也会一并移除；之后可以通过「恢复预设规则」找回。", {
          name: rule.name,
        })
      : t("删除「{name}」后，关联的规则配置项也会一并移除，且无法恢复。", {
          name: rule.name,
        }),
    t("删除规则"),
    async () => {
      try {
        await api.deleteRule(rule.id);
        emit("notify", t("已删除规则「{name}」", { name: rule.name }), "ok");
        if (view.value === "workspace" && currentRuleId.value === rule.id) {
          view.value = "library";
          validation.value = null;
          preview.value = null;
        }
        void loadRules();
      } catch (err) {
        emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
      }
    },
  );
}

function requestDeleteCurrent() {
  if (!currentRuleId.value) {
    requestBackToLibrary();
    return;
  }
  requestDeleteRule({
    id: currentRuleId.value,
    name: draft.value.name,
    description: draft.value.description,
    status: draft.value.status,
    source: draft.value.source,
    stats: draftStatsFallback(),
    updatedAt: draft.value.updatedAt,
    publishedAt: draft.value.publishedAt,
    publicGroups: publicGroups.value,
    publicUrl: publicUrl.value,
  });
}

async function copyCurrentUrl() {
  if (!publicUrl.value) return;
  const ok = await copyText(publicUrl.value);
  emit("notify", ok ? t("已复制规则地址") : t("复制失败，请手动复制"), ok ? "ok" : "err");
}

function closeConfirm() {
  confirmOpen.value = false;
  confirmAction = null;
}

function inspectCurrent() {
  if (currentRuleId.value) {
    emit("openInspect", currentRuleId.value);
    return;
  }
  emit("notify", t("请先保存草稿或发布规则，再进行规则检验"), "err");
}

function inspectRule(rule: RuleSummary) {
  emit("openInspect", rule.id);
}

// ---------------------------------------------------------------------------
// Global window handlers
// ---------------------------------------------------------------------------

watch(
  [view, workspaceDirty],
  () => {
    if (view.value === "workspace") {
      emit("dirtyChange", workspaceDirty.value, workspaceDirty.value ? 1 : 0);
    } else {
      emit("dirtyChange", false, 0);
    }
  },
  { immediate: true },
);

function onBeforeUnload(event: BeforeUnloadEvent) {
  if (view.value === "workspace" && workspaceDirty.value) {
    event.preventDefault();
    event.returnValue = "";
  }
}

onMounted(() => {
  void loadRules();
  void loadDefaultGroup();
  window.addEventListener("beforeunload", onBeforeUnload);
});

onBeforeUnmount(() => {
  if (validateTimer) clearTimeout(validateTimer);
  if (previewTimer) clearTimeout(previewTimer);
  window.removeEventListener("beforeunload", onBeforeUnload);
  emit("dirtyChange", false, 0);
});
</script>
<template>
  <div class="st-page st-settings-page st-rule-page">
    <template v-if="view === 'library'">
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--blue">
            <FileText class="h-3.5 w-3.5" />
          </span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("规则管理") }}</h2>
            <p class="st-card-meta">
              {{
                t(
                  "从规则配置中解析结构化草稿，编辑后校验并预览 Clash / FlClash 导入效果；发布为 Subgate 规则，可加入规则配置并与其他用户分享。",
                )
              }}
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            :loading="restoringPreset"
            @click="requestRestorePreset"
          >
            <RotateCcw class="h-3.5 w-3.5" />
            {{ t("恢复预设规则") }}
          </UiButton>
          <UiButton type="button" variant="primary" size="sm" @click="openSourcePicker">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建规则") }}
          </UiButton>
        </div>
      </section>

      <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--blue"><FileText class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("规则总数") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ libraryStats.total }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--green"><CheckCircle2 class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("已发布") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ libraryStats.published }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--amber"><Pencil class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("草稿") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ libraryStats.draft }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--teal"><Globe class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("已加入规则配置") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ libraryStats.exposed }}</p>
          </div>
        </div>
      </div>

      <section class="st-card space-y-3 p-3.5">
        <div class="st-rule-library-toolbar flex flex-wrap items-center justify-between gap-2">
          <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
            <div class="st-rule-library-search min-w-[200px] flex-1">
              <el-input
                v-model="ruleQuery"
                :aria-label="t('搜索规则')"
                :placeholder="t('搜索规则名称、来源或说明')"
                clearable
              >
                <template #prefix>
                  <Search class="h-3.5 w-3.5" />
                </template>
              </el-input>
            </div>
            <div class="st-rule-library-filters flex flex-wrap items-center gap-1.5">
              <UiButton
                type="button"
                :variant="ruleFilter === 'all' ? 'primary' : 'quiet'"
                size="sm"
                @click="ruleFilter = 'all'"
              >
                {{ t("全部") }}
              </UiButton>
              <UiButton
                type="button"
                :variant="ruleFilter === 'published' ? 'primary' : 'quiet'"
                size="sm"
                @click="ruleFilter = 'published'"
              >
                {{ t("已发布") }}
              </UiButton>
              <UiButton
                type="button"
                :variant="ruleFilter === 'draft' ? 'primary' : 'quiet'"
                size="sm"
                @click="ruleFilter = 'draft'"
              >
                {{ t("草稿") }}
              </UiButton>
            </div>
          </div>
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            class="st-rule-refresh-btn"
            :title="t('刷新')"
            :aria-label="t('刷新')"
            :loading="loadingRules"
            @click="loadRules"
          >
            <RefreshCw class="h-3.5 w-3.5" />
            <span class="st-rule-refresh-label">{{ t("刷新") }}</span>
          </UiButton>
        </div>

        <UiPageLoading v-if="loadingRules && !rulesLoaded" :label="t('正在加载规则...')" />
        <div
          v-else-if="rulesError && !rulesLoaded"
          class="flex flex-col items-center gap-3 py-12 text-center"
        >
          <p class="text-sm font-medium text-danger">{{ t("加载规则失败：{error}", { error: rulesError }) }}</p>
          <UiButton type="button" variant="quiet" size="sm" @click="loadRules">{{ t("重新加载") }}</UiButton>
        </div>
        <div
          v-else-if="!rules.length"
          class="flex flex-col items-center gap-3 rounded-card border border-dashed border-line px-4 py-12 text-center"
        >
          <span class="st-head-icon st-head-icon--blue"><FileText class="h-4 w-4" /></span>
          <div>
            <p class="text-sm font-medium text-ink">{{ t("还没有规则") }}</p>
            <p class="mt-1 text-xs text-ink-3">
              {{ t("从规则配置中选择一个规则来源，或填写外部规则地址，编辑并发布属于你的 Subgate 规则。") }}
            </p>
          </div>
          <div class="flex flex-wrap items-center justify-center gap-2">
            <UiButton type="button" variant="primary" size="sm" @click="openSourcePicker">
              <Plus class="h-3.5 w-3.5" />
              {{ t("从来源新建规则") }}
            </UiButton>
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              :loading="restoringPreset"
              @click="requestRestorePreset"
            >
              <RotateCcw class="h-3.5 w-3.5" />
              {{ t("恢复预设规则") }}
            </UiButton>
          </div>
        </div>
        <div
          v-else-if="!filteredRules.length"
          class="rounded-card border border-dashed border-line px-4 py-10 text-center text-sm text-ink-3"
        >
          {{ t("没有匹配当前筛选条件的规则") }}
        </div>
        <div v-else class="space-y-2.5">
          <article v-for="rule in filteredRules" :key="rule.id" class="st-rule-card">
            <div class="st-rule-card-main">
              <div class="flex flex-wrap items-center gap-2">
                <h3 class="st-rule-name">{{ rule.name }}</h3>
                <span class="st-rule-badge" :class="statusBadgeClass(rule.status)">
                  {{ ruleStatusLabel(rule.status) }}
                </span>
                <span v-if="rule.publicGroups.length" class="st-rule-badge st-rule-badge--public">
                  {{ t("已加入规则配置") }} · {{ rule.publicGroups.join(" / ") }}
                </span>
                <span v-else class="st-rule-badge st-rule-badge--muted">
                  {{ t("未加入规则配置") }}
                </span>
              </div>
              <p v-if="rule.description" class="st-rule-desc">{{ rule.description }}</p>
              <p class="st-rule-meta">
                {{ rule.source.label || t("手动内容") }}
                <template v-if="rule.source.group"> · {{ rule.source.group }}</template>
                · {{ t("更新于 {time}", { time: formatTime(rule.updatedAt) }) }}
              </p>
              <div class="st-rule-chips">
                <span class="st-rule-chip">{{ t("规则条目 {count}", { count: rule.stats.enabledEntries }) }}</span>
                <span class="st-rule-chip">{{ t("规则集 {count}", { count: rule.stats.urlEntries }) }}</span>
                <span class="st-rule-chip">{{ t("内联规则 {count}", { count: rule.stats.inlineEntries }) }}</span>
                <span class="st-rule-chip">{{ t("策略组 {count}", { count: rule.stats.groupCount }) }}</span>
                <span v-if="rule.stats.extraRules" class="st-rule-chip">
                  {{ t("动态追加 {count}", { count: rule.stats.extraRules }) }}
                </span>
              </div>
            </div>
            <div class="st-rule-actions">
              <UiButton type="button" variant="quiet" size="sm" @click="openRule(rule, true)">
                <Eye class="h-3.5 w-3.5" />
                {{ t("查看") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" @click="openRule(rule, false)">
                <Pencil class="h-3.5 w-3.5" />
                {{ t("编辑") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" @click="inspectRule(rule)">
                <ScanSearch class="h-3.5 w-3.5" />
                {{ t("检验") }}
              </UiButton>
              <UiButton
                v-if="rule.status !== 'published'"
                type="button"
                variant="quiet"
                size="sm"
                @click="openRuleForPublish(rule)"
              >
                <Send class="h-3.5 w-3.5" />
                {{ t("发布") }}
              </UiButton>
              <UiButton
                v-if="rule.publicUrl"
                type="button"
                variant="quiet"
                size="sm"
                :title="t('复制规则地址')"
                :aria-label="t('复制规则地址')"
                @click="copyRuleUrl(rule)"
              >
                <Copy class="h-3.5 w-3.5" />
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :title="t('删除规则')"
                :aria-label="t('删除规则')"
                @click="requestDeleteRule(rule)"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </UiButton>
            </div>
          </article>
        </div>
      </section>
    </template>

    <template v-else-if="view === 'workspace'">
      <DraftSaveBar
        v-if="workspaceDirty && !readOnlyMode"
        :dirty="workspaceDirty"
        :dirty-count="1"
        :saving="savingDraft"
        :hint="t('保存后立即生效，支持 Ctrl/⌘ + S 快捷保存')"
        :compact-hint="t('保存后立即生效')"
        :save-label="isPublished ? t('保存更改') : t('保存草稿')"
        @save="saveDraft"
        @reset="revertDraft"
      />

      <section class="st-card st-rule-workspace-head p-4">
        <div class="st-rule-workspace-top flex flex-wrap items-start justify-between gap-3">
          <div class="st-rule-workspace-info min-w-0 flex-1">
            <div class="st-rule-workspace-id flex flex-wrap items-center gap-2">
              <UiButton type="button" variant="quiet" size="sm" @click="requestBackToLibrary">
                <ArrowLeft class="h-3.5 w-3.5" />
                {{ t("返回规则库") }}
              </UiButton>
              <el-input
                v-if="!readOnlyMode"
                v-model="draft.name"
                class="st-rule-name-input"
                :aria-label="t('规则名称')"
                :placeholder="t('规则名称')"
                maxlength="200"
              />
              <h2 v-else class="st-rule-workspace-title">{{ draft.name }}</h2>
              <span class="st-rule-badge" :class="statusBadgeClass(draft.status)">
                {{ ruleStatusLabel(draft.status) }}
              </span>
              <span v-if="workspaceDirty && !readOnlyMode" class="st-rule-badge st-rule-badge--warn">
                {{ t("有未保存的修改") }}
              </span>
              <span v-if="readOnlyMode" class="st-rule-badge st-rule-badge--muted">
                <Lock class="mr-1 inline h-3 w-3" />
                {{ t("查看模式") }}
              </span>
            </div>
            <p class="st-rule-meta mt-2">
              {{ t("来源规则：{label}", { label: draft.source.label || t("手动内容") }) }}
              <template v-if="draft.source.group"> · {{ draft.source.group }}</template>
              <template v-if="draft.source.url"> · <span class="mono">{{ draft.source.url }}</span></template>
            </p>
            <div v-if="!readOnlyMode" class="mt-2 max-w-2xl">
              <el-input
                v-model="draft.description"
                :aria-label="t('规则说明')"
                :placeholder="t('规则说明（可选）')"
                maxlength="240"
              />
            </div>
            <p v-else-if="draft.description" class="st-rule-desc mt-2">{{ draft.description }}</p>
            <p v-if="errorsName" class="st-field-error">{{ errorsName }}</p>
            <p v-if="savingError" class="st-field-error">{{ savingError }}</p>
          </div>
          <div class="st-rule-head-actions flex flex-wrap items-center gap-2">
            <div class="st-rule-mode-switch" role="group" :aria-label="t('查看或编辑模式')">
              <button
                type="button"
                class="st-rule-mode-btn"
                :class="{ active: readOnlyMode }"
                :disabled="!readOnlyMode && workspaceDirty"
                @click="enterReadOnly"
              >
                <Eye class="h-3.5 w-3.5" />
                {{ t("查看") }}
              </button>
              <button
                type="button"
                class="st-rule-mode-btn"
                :class="{ active: !readOnlyMode }"
                :disabled="!readOnlyMode"
                @click="enterEditMode"
              >
                <Pencil class="h-3.5 w-3.5" />
                {{ t("编辑") }}
              </button>
            </div>
            <UiButton type="button" variant="quiet" size="sm" class="st-rule-head-dup" :loading="validating" @click="openValidateTab">
              <CircleAlert class="h-3.5 w-3.5" />
              {{ t("校验") }}
              <span v-if="errorCount" class="st-rule-count-badge st-rule-count-badge--err">{{ errorCount }}</span>
              <span v-else-if="warningCount" class="st-rule-count-badge st-rule-count-badge--warn">{{ warningCount }}</span>
            </UiButton>
            <UiButton type="button" variant="quiet" size="sm" class="st-rule-head-dup" @click="openPreviewTab">
              <FlaskConical class="h-3.5 w-3.5" />
              {{ t("预览") }}
            </UiButton>
            <template v-if="!readOnlyMode">
              <UiButton type="button" variant="quiet" size="sm" class="st-rule-head-save" :loading="savingDraft" @click="saveDraft">
                <Save class="h-3.5 w-3.5" />
                {{ isPublished ? t("保存更改") : t("保存草稿") }}
              </UiButton>
              <UiButton v-if="!isPublished" type="button" variant="primary" size="sm" class="st-rule-head-primary" @click="openPublishDialog">
                <Send class="h-3.5 w-3.5" />
                {{ t("发布") }}
              </UiButton>
              <UiButton v-else type="button" variant="primary" size="sm" class="st-rule-head-primary" @click="openPublicDialog">
                <Globe class="h-3.5 w-3.5" />
                {{ t("规则配置") }}
              </UiButton>
            </template>
            <UiButton v-if="currentRuleId" type="button" variant="quiet" size="sm" class="st-rule-head-inspect" @click="inspectCurrent">
              <ScanSearch class="h-3.5 w-3.5" />
              {{ t("规则检验") }}
            </UiButton>
            <UiButton
              v-if="currentRuleId"
              type="button"
              variant="quiet"
              size="sm"
              class="st-rule-head-delete"
              :title="t('删除规则')"
              :aria-label="t('删除规则')"
              @click="requestDeleteCurrent"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </UiButton>
          </div>
        </div>
        <div
          v-if="publicGroups.length"
          class="st-rule-public-info mt-3 rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-3"
        >
          <div class="st-rule-public-info-head">
            <Globe class="h-3.5 w-3.5 shrink-0" />
            <span>{{ t("已加入规则配置") }}：</span>
            <span v-for="group in publicGroups" :key="group" class="st-rule-public-chip">{{ group }}</span>
          </div>
          <div class="st-rule-public-url-row">
            <span class="mono break-all">{{ publicUrl }}</span>
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              class="st-rule-public-copy"
              :title="t('复制规则地址')"
              :aria-label="t('复制规则地址')"
              @click="copyCurrentUrl"
            >
              <Copy class="h-3.5 w-3.5" />
            </UiButton>
          </div>
        </div>
      </section>

      <nav class="st-rule-tabs" :aria-label="t('规则编辑步骤')">
        <button
          type="button"
          class="st-rule-tab"
          :class="{ active: workspaceTab === 'content' }"
          @click="workspaceTab = 'content'"
        >
          <FileText class="h-3.5 w-3.5" />
          {{ t("规则内容") }}
          <span class="st-rule-tab-badge">{{ t("静态") }}</span>
        </button>
        <button
          type="button"
          class="st-rule-tab"
          :class="{ active: workspaceTab === 'policy' }"
          @click="workspaceTab = 'policy'"
        >
          <Sparkles class="h-3.5 w-3.5" />
          {{ t("动态能力") }}
          <span class="st-rule-tab-badge st-rule-tab-badge--dynamic">{{ t("动态") }}</span>
        </button>
        <button
          type="button"
          class="st-rule-tab"
          :class="{ active: workspaceTab === 'validate' }"
          @click="workspaceTab = 'validate'"
        >
          <CheckCircle2 class="h-3.5 w-3.5" />
          {{ t("校验") }}
          <span
            v-if="errorCount || warningCount"
            class="st-rule-count-badge"
            :class="errorCount ? 'st-rule-count-badge--err' : 'st-rule-count-badge--warn'"
          >
            {{ errorCount || warningCount }}
          </span>
        </button>
        <button
          type="button"
          class="st-rule-tab"
          :class="{ active: workspaceTab === 'preview' }"
          @click="workspaceTab = 'preview'"
        >
          <FlaskConical class="h-3.5 w-3.5" />
          {{ t("预览") }}
        </button>
      </nav>

      <TabPanelTransition>
      <div :key="workspaceTab" class="st-rule-tab-body">
      <template v-if="workspaceTab === 'content'">
        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue">
                <FileText class="h-3.5 w-3.5" />
              </span>
              <div>
                <h3>{{ t("静态规则内容") }}</h3>
                <p class="st-settings-block-desc">
                  {{
                    t(
                      "解析自来源规则，可调整条目顺序、启停、目标分组与匹配内容；发布后由 Subgate 动态渲染为规则配置，不再依赖静态文件",
                    )
                  }}
                </p>
              </div>
            </div>
            <div v-if="!readOnlyMode" class="flex flex-wrap gap-2">
              <UiButton type="button" variant="primary" size="sm" @click="addEntry('inline')">
                <Plus class="h-3.5 w-3.5" />
                {{ t("添加规则") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" @click="addEntry('url')">
                <Plus class="h-3.5 w-3.5" />
                {{ t("添加规则集") }}
              </UiButton>
            </div>
            <span v-else class="st-rule-badge st-rule-badge--muted">
              <Lock class="mr-1 inline h-3 w-3" />
              {{ t("查看模式") }}
            </span>
          </header>
          <div class="st-settings-section-body space-y-3">
            <div
              v-if="!draft.spec.entries.length"
              class="rounded-card border border-dashed border-line px-4 py-8 text-center text-sm text-ink-3"
            >
              {{ t("还没有规则条目，点击「添加规则」或「添加规则集」开始编写") }}
            </div>
            <div v-else class="st-rule-entry-list">
              <div
                v-for="(entry, index) in draft.spec.entries"
                :key="entry.id"
                class="st-rule-entry"
                :class="{
                  'st-rule-entry--disabled': !entry.enabled,
                  'st-rule-entry--invalid': Boolean(firstEntryIssue(entry.id)),
                }"
              >
                <div class="st-rule-entry-head">
                  <div class="st-rule-entry-order">
                    <UiButton
                      type="button"
                      variant="quiet"
                      size="sm"
                      :disabled="readOnlyMode || index === 0"
                      :aria-label="t('上移')"
                      :title="t('上移')"
                      @click="moveEntry(index, -1)"
                    >
                      <ArrowUp class="h-3.5 w-3.5" />
                    </UiButton>
                    <span class="st-rule-entry-index">{{ index + 1 }}</span>
                    <UiButton
                      type="button"
                      variant="quiet"
                      size="sm"
                      :disabled="readOnlyMode || index === draft.spec.entries.length - 1"
                      :aria-label="t('下移')"
                      :title="t('下移')"
                      @click="moveEntry(index, 1)"
                    >
                      <ArrowDown class="h-3.5 w-3.5" />
                    </UiButton>
                  </div>
                  <span
                    class="st-rule-entry-kind st-rule-badge"
                    :class="entry.kind === 'url' ? 'st-rule-badge--url' : 'st-rule-badge--inline'"
                  >
                    {{ entryKindLabel(entry.kind) }}
                  </span>
                  <el-input
                    :model-value="entry.value"
                    :disabled="readOnlyMode"
                    class="st-rule-entry-value mono flex-1"
                    :aria-label="entry.kind === 'url' ? t('规则集地址') : t('规则匹配内容')"
                    :placeholder="
                      entry.kind === 'url'
                        ? 'https://example.com/rules.list'
                        : t('例如：DOMAIN-SUFFIX,example.com')
                    "
                    @update:model-value="onEntryValueInput(index, $event)"
                  />
                  <UiSelect
                    :model-value="entry.target"
                    :options="targetOptions"
                    :disabled="readOnlyMode"
                    class="st-rule-entry-target"
                    :aria-label="t('目标分组')"
                    @update:model-value="onEntryTargetChange(index, $event)"
                  />
                  <UiSwitch
                    v-model="entry.enabled"
                    :disabled="readOnlyMode"
                    class="st-rule-entry-toggle"
                    :label="t('启用该规则')"
                  />
                  <UiButton
                    v-if="!readOnlyMode"
                    type="button"
                    variant="quiet"
                    size="sm"
                    class="st-rule-entry-delete"
                    :aria-label="t('删除规则')"
                    :title="t('删除规则')"
                    @click="removeEntry(index)"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                  </UiButton>
                </div>
                <p v-if="firstEntryIssue(entry.id)" class="st-field-error st-rule-entry-error">
                  {{ firstEntryIssue(entry.id) }}
                </p>
              </div>
            </div>
            <p class="st-hint">
              {{
                t(
                  "内联规则示例：DOMAIN-SUFFIX,example.com、IP-CIDR,10.0.0.0/8、GEOIP,CN、FINAL；规则集使用 http(s) 地址",
                )
              }}
            </p>
          </div>
        </section>

        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal">
                <Globe class="h-3.5 w-3.5" />
              </span>
              <div>
                <h3>{{ t("策略组与来源选项") }}</h3>
                <p class="st-settings-block-desc">
                  {{
                    t(
                      "以下为来源规则的静态策略组定义，可直接删除分组并处理引用；运行时的地区分组、自动选择与兜底组由动态能力按实际节点生成",
                    )
                  }}
                </p>
              </div>
            </div>
            <span class="st-rule-badge st-rule-badge--source">
              {{ t("静态定义") }} · {{ t("{count} 个策略组", { count: draft.spec.groups.length }) }}
            </span>
          </header>
          <div class="st-settings-section-body space-y-3">
            <div v-if="!draft.spec.groups.length" class="st-hint">
              {{ t("来源规则未定义策略组") }}
            </div>
            <div v-else class="st-rule-group-grid grid grid-cols-1 gap-2 md:grid-cols-2 xl:grid-cols-3">
              <div v-for="group in draft.spec.groups" :key="group.name" class="st-rule-group">
                <div class="flex items-start justify-between gap-2">
                  <div class="flex min-w-0 flex-wrap items-center gap-2">
                    <h4 class="st-rule-group-name">{{ group.name }}</h4>
                    <span class="st-rule-badge st-rule-badge--muted">{{ group.kind }}</span>
                  </div>
                  <button
                    v-if="!readOnlyMode"
                    type="button"
                    class="st-rule-group-del"
                    :title="t('删除分组')"
                    :aria-label="t('删除分组「{name}」', { name: group.name })"
                    @click="requestRemoveGroup(group)"
                  >
                    <Trash2 class="h-3 w-3" />
                  </button>
                </div>
                <div v-if="group.members.length" class="mt-1.5 flex flex-wrap gap-1">
                  <span
                    v-for="(member, mIndex) in group.members.slice(0, 8)"
                    :key="member + mIndex"
                    class="st-rule-chip mono"
                  >
                    {{ groupMemberLabel(member) }}
                  </span>
                  <span v-if="group.members.length > 8" class="st-rule-chip">
                    +{{ group.members.length - 8 }}
                  </span>
                </div>
                <p v-if="group.testUrl" class="mt-1.5 break-all text-[11px] text-ink-3 mono">
                  {{ group.testUrl }}
                  <template v-if="group.interval"> · {{ t("{seconds} 秒", { seconds: group.interval }) }}</template>
                </p>
              </div>
            </div>
            <p
              v-if="draft.spec.options.clashRuleBase || draft.spec.options.extraLines.length"
              class="st-hint"
            >
              {{ t("保留来源选项：{base}", { base: draft.spec.options.clashRuleBase || t("无") }) }} ·
              {{ t("附加行 {count} 条", { count: draft.spec.options.extraLines.length }) }}
            </p>
          </div>
        </section>
      </template>

      <template v-else-if="workspaceTab === 'policy'">
        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--violet">
                <Sparkles class="h-3.5 w-3.5" />
              </span>
              <div>
                <h3>{{ t("动态能力") }}</h3>
                <p class="st-settings-block-desc">
                  {{
                    t(
                      "这些能力由 Subgate 网关在转换 Clash / Mihomo 响应时动态应用，能根据实际订阅节点自动生成地区分组、选择器成员与追加规则",
                    )
                  }}
                </p>
              </div>
            </div>
            <span class="st-rule-badge st-rule-badge--dynamic">{{ t("动态") }}</span>
          </header>
          <div class="st-settings-section-body">
            <RulePolicyEditor :model-value="draft.profile" :disabled="readOnlyMode" />
          </div>
        </section>
      </template>

      <template v-else-if="workspaceTab === 'validate'">
        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--green">
                <ShieldCheck class="h-3.5 w-3.5" />
              </span>
              <div>
                <h3>{{ t("规则校验") }}</h3>
                <p class="st-settings-block-desc">
                  {{ t("检查域名、网段、规则类型、目标分组引用、兜底规则与动态策略配置") }}
                </p>
              </div>
            </div>
            <UiButton type="button" variant="quiet" size="sm" :loading="validating" @click="runValidate">
              <RefreshCw class="h-3.5 w-3.5" />
              {{ t("重新校验") }}
            </UiButton>
          </header>
          <div class="st-settings-section-body space-y-3">
            <el-alert
              v-if="validationError"
              :title="t('校验请求失败：{error}', { error: validationError })"
              type="error"
              :closable="false"
              show-icon
            />
            <div
              class="st-rule-validation-summary"
              :class="{
                'is-ok': validation?.ok,
                'is-error': Boolean(validation) && !validation?.ok,
              }"
            >
              <component
                :is="validation?.ok ? CheckCircle2 : CircleAlert"
                class="h-5 w-5 shrink-0"
              />
              <div class="min-w-0">
                <p class="text-sm font-medium">
                  {{
                    validation
                      ? validation.ok
                        ? t("校验通过")
                        : t("校验未通过，请修复错误后再发布")
                      : t("正在校验...")
                  }}
                </p>
                <p class="text-xs text-ink-3">
                  {{ t("{errors} 个错误 · {warnings} 个警告", { errors: errorCount, warnings: warningCount }) }}
                </p>
              </div>
              <div
                v-if="validation"
                class="flex flex-wrap gap-x-3 gap-y-1 text-xs text-ink-3 lg:ml-auto"
              >
                <span>
                  {{ t("条目 {total} 条（启用 {enabled} 条）", { total: validation.stats.entryCount, enabled: validation.stats.enabledEntries }) }}
                </span>
                <span>{{ t("策略组 {count} 个", { count: validation.stats.groupCount }) }}</span>
                <span>{{ t("动态追加 {count} 条", { count: validation.stats.extraRules }) }}</span>
              </div>
            </div>
            <p v-if="validation?.ok && !issues.length" class="st-hint">
              {{ t("没有发现需要处理的问题，可以前往「预览」查看 Clash / FlClash 导入效果") }}
            </p>
            <ul v-else-if="issues.length" class="space-y-2">
              <li
                v-for="(issue, index) in issues"
                :key="index + issue.code"
                class="st-rule-issue"
                :class="'st-rule-issue--' + issue.severity"
              >
                <component
                  :is="issue.severity === 'warning' ? TriangleAlert : CircleAlert"
                  class="h-4 w-4 shrink-0"
                />
                <div class="min-w-0 flex-1">
                  <p class="text-sm text-ink">{{ ruleIssueText(issue) }}</p>
                  <div class="mt-1 flex flex-wrap items-center gap-1.5 text-[11px] text-ink-3">
                    <span v-if="issue.field" class="st-rule-chip">{{ ruleFieldLabel(issue.field) }}</span>
                    <span class="mono">{{ issue.code }}</span>
                  </div>
                </div>
                <UiButton
                  v-if="issue.field === 'entries' || issue.field === 'name'"
                  type="button"
                  variant="quiet"
                  size="sm"
                  @click="workspaceTab = 'content'"
                >
                  {{ t("前往修改") }}
                </UiButton>
                <UiButton
                  v-else-if="issue.field === 'extraRules' || issue.field === 'profile'"
                  type="button"
                  variant="quiet"
                  size="sm"
                  @click="workspaceTab = 'policy'"
                >
                  {{ t("前往修改") }}
                </UiButton>
              </li>
            </ul>
          </div>
        </section>
      </template>

      <template v-else>
        <section class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue">
                <FlaskConical class="h-3.5 w-3.5" />
              </span>
              <div>
                <h3>{{ t("Clash / FlClash 导入预览") }}</h3>
                <p class="st-settings-block-desc">
                  {{ t("模拟规则导入客户端后的策略组、规则顺序与路由结果；预览数据来自当前草稿，不会影响已发布规则") }}
                </p>
              </div>
            </div>
            <UiButton type="button" variant="quiet" size="sm" :loading="previewLoading" @click="fetchPreview()">
              <RefreshCw class="h-3.5 w-3.5" />
              {{ t("刷新预览") }}
            </UiButton>
          </header>
          <div class="st-settings-section-body space-y-4">
            <el-alert
              v-if="previewError"
              :title="t('加载预览失败：{error}', { error: previewError })"
              type="error"
              :closable="false"
              show-icon
            />
            <div v-if="previewLoading && !preview" class="py-8 text-center text-sm text-ink-3">
              {{ t("正在生成预览...") }}
            </div>
            <template v-if="preview">
              <div class="st-rule-preview-block">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <h4 class="st-settings-block-title">{{ t("路由测试") }}</h4>
                  <div class="flex flex-wrap gap-1.5">
                    <button
                      v-for="sample in ['www.google.com', 'www.bilibili.com', 'api.openai.com']"
                      :key="sample"
                      type="button"
                      class="st-rule-sample"
                      @click="selectRouteExample(sample)"
                    >
                      {{ sample }}
                    </button>
                  </div>
                </div>
                <div class="mt-2 flex flex-col gap-2 sm:flex-row">
                  <el-input
                    v-model="routeTestInput"
                    :aria-label="t('测试域名或 IP')"
                    :placeholder="t('输入域名或 IP，例如 www.google.com')"
                    class="mono"
                    @keyup.enter="runRouteTest"
                  />
                  <UiButton type="button" variant="primary" size="sm" :loading="routeTesting" @click="runRouteTest">
                    <ScanSearch class="h-3.5 w-3.5" />
                    {{ t("测试路由") }}
                  </UiButton>
                </div>
                <div
                  v-if="preview.routeTest"
                  class="st-rule-route-result mt-2"
                  :class="{
                    'is-matched': preview.routeTest.matched && preview.routeTest.validInput,
                    'is-invalid': !preview.routeTest.validInput,
                  }"
                >
                  <p class="text-sm" :class="{ 'st-field-error': !preview.routeTest.validInput }">
                    <template v-if="!preview.routeTest.validInput">
                      {{ t("输入不是有效的域名、IP 或 URL") }}
                    </template>
                    <template v-else-if="preview.routeTest.matched">
                      {{
                        t("匹配 {kind}：{rule} → 目标分组「{target}」", {
                          kind: routeKindLabel,
                          rule: preview.routeTest.rule ?? "",
                          target: preview.routeTest.target ?? "",
                        })
                      }}
                    </template>
                    <template v-else>{{ t("未匹配到可离线验证的内联规则或动态追加规则") }}</template>
                  </p>
                  <p
                    v-if="preview.routeTest.validInput && preview.routeTest.skippedRulesets > 0"
                    class="st-hint mt-1"
                  >
                    {{
                      t(
                        "另有 {count} 条规则集（外部列表）需在客户端解析，无法在本地预览中展开匹配",
                        { count: preview.routeTest.skippedRulesets },
                      )
                    }}
                  </p>
                </div>
                <p v-else class="st-hint mt-2">
                  {{ t("输入域名或 IP 可验证当前规则命中顺序与目标分组") }}
                </p>
              </div>

              <div class="st-rule-preview-block">
                <div class="flex flex-wrap items-center gap-2">
                  <h4 class="st-settings-block-title">{{ t("运行时动态地区分组") }}</h4>
                  <span class="st-pill st-pill--compact">{{ t("动态") }}</span>
                </div>
                <p class="st-hint mt-1">
                  {{ t("以下为按当前命名格式与内置地区词表预测的常见地区组示例；实际分组以订阅节点为准") }}
                </p>
                <div class="mt-2 flex flex-wrap gap-1.5">
                  <span v-for="name in preview.dynamicGroupsHint" :key="name" class="st-rule-chip">
                    {{ name }}
                  </span>
                </div>
              </div>

              <div class="st-rule-preview-block">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex items-center gap-2">
                    <h4 class="st-settings-block-title">{{ t("策略组预览") }}</h4>
                    <span class="st-rule-badge st-rule-badge--source">
                      {{ t("静态定义") }} · {{ preview.groups.length }}
                    </span>
                  </div>
                  <UiButton
                    v-if="preview.groups.length > 8"
                    type="button"
                    variant="quiet"
                    size="sm"
                    @click="showAllPreviewGroups = !showAllPreviewGroups"
                  >
                    {{ showAllPreviewGroups ? t("收起") : t("展开全部") }}
                  </UiButton>
                </div>
                <div v-if="!preview.groups.length" class="st-hint mt-2">
                  {{ t("当前规则未定义策略组") }}
                </div>
                <div v-else class="mt-2 grid grid-cols-1 gap-2 md:grid-cols-2 xl:grid-cols-3">
                  <div v-for="group in previewGroupsVisible" :key="group.name" class="st-rule-group">
                    <div class="flex flex-wrap items-center gap-2">
                      <h5 class="st-rule-group-name">{{ group.name }}</h5>
                      <span class="st-rule-badge st-rule-badge--muted">{{ group.kind }}</span>
                    </div>
                    <div v-if="group.members.length" class="mt-1.5 flex flex-wrap gap-1">
                      <span
                        v-for="(member, mIndex) in group.members.slice(0, 6)"
                        :key="member + mIndex"
                        class="st-rule-chip mono"
                      >
                        {{ groupMemberLabel(member) }}
                      </span>
                      <span v-if="group.members.length > 6" class="st-rule-chip">
                        +{{ group.members.length - 6 }}
                      </span>
                    </div>
                  </div>
                </div>
              </div>

              <div class="st-rule-preview-block">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <h4 class="st-settings-block-title">{{ t("导入后的规则列表") }}</h4>
                  <span class="st-hint">
                    {{ t("启用条目 {enabled} 条 · 动态追加 {extra} 条", { enabled: preview.totals.enabledEntries, extra: preview.totals.extraRules }) }}
                  </span>
                </div>
                <div class="st-rule-client-rules mt-2">
                  <div v-if="!previewRulesVisible.length" class="st-hint p-3">
                    {{ t("没有启用的规则条目") }}
                  </div>
                  <div
                    v-for="(row, index) in previewRulesVisible"
                    :key="row.key"
                    class="st-rule-client-rule"
                  >
                    <span class="st-rule-client-index">{{ index + 1 }}</span>
                    <span
                      class="st-rule-badge"
                      :class="
                        row.kind === 'extra'
                          ? 'st-rule-badge--dynamic'
                          : row.kind === 'url'
                            ? 'st-rule-badge--url'
                            : 'st-rule-badge--inline'
                      "
                    >
                      {{
                        row.kind === "extra"
                          ? t("动态追加")
                          : row.kind === "url"
                            ? t("规则集")
                            : t("内联规则")
                      }}
                    </span>
                    <span class="min-w-0 flex-1 truncate mono" :title="row.value">{{ row.value }}</span>
                    <span class="st-rule-client-target">{{ row.target }}</span>
                  </div>
                </div>
                <p v-if="previewRuleRows.length > previewRulesVisible.length" class="st-hint mt-1">
                  {{
                    t("仅显示前 {shown} 条，共 {total} 条", {
                      shown: previewRulesVisible.length,
                      total: previewRuleRows.length,
                    })
                  }}
                </p>
              </div>

              <div class="st-rule-preview-block">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex items-center gap-2">
                    <h4 class="st-settings-block-title">{{ t("动态渲染的 INI") }}</h4>
                    <span class="st-pill st-pill--compact">{{ t("动态") }}</span>
                  </div>
                  <div class="flex flex-wrap gap-2">
                    <UiButton
                      type="button"
                      variant="quiet"
                      size="sm"
                      @click="renderedIniOpen = !renderedIniOpen"
                    >
                      <FileText class="h-3.5 w-3.5" />
                      {{ renderedIniOpen ? t("收起") : t("查看") }}
                    </UiButton>
                    <UiButton type="button" variant="quiet" size="sm" @click="copyRenderedIni">
                      <Copy class="h-3.5 w-3.5" />
                      {{ t("复制") }}
                    </UiButton>
                  </div>
                </div>
                <el-input
                  v-if="renderedIniOpen"
                  type="textarea"
                  :rows="12"
                  readonly
                  :model-value="preview.renderedIni"
                  class="mono mt-2"
                  :aria-label="t('动态渲染的 INI')"
                />
                <p v-else class="st-hint mt-1">
                  {{
                    t(
                      "发布后由 /__sg/rules/{id}.ini 动态生成，并可被 Clash / Mihomo 客户端与转换后端读取",
                      { id: currentRuleId || "dyn-…" },
                    )
                  }}
                </p>
              </div>
            </template>
          </div>
        </section>
      </template>
      </div>
      </TabPanelTransition>
    </template>

    <UiDialog
      :open="sourceDialogOpen"
      size="lg"
      :title="t('新建规则：选择来源')"
      :description="t('从规则配置中选择规则来源，或填写外部规则地址，解析为结构化草稿；解析后只会生成草稿，发布前不会影响规则配置')"
      @update:open="(value) => !value && !parsingKey && (sourceDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-input
          v-model="sourceSearch"
          :aria-label="t('搜索来源规则')"
          :placeholder="t('搜索名称、分组或地址')"
          clearable
        />
        <p v-if="sourceError" class="st-field-error" role="alert">{{ sourceError }}</p>
        <div v-if="sourcesLoading" class="py-8 text-center text-sm text-ink-3">
          {{ t("正在读取规则配置中的规则来源...") }}
        </div>
        <div v-else-if="sourcesError" class="flex flex-col items-center gap-3 py-8 text-center">
          <p class="text-sm text-danger">{{ t("加载来源失败：{error}", { error: sourcesError }) }}</p>
          <UiButton type="button" variant="quiet" size="sm" @click="loadSources">
            {{ t("重新加载") }}
          </UiButton>
        </div>
        <p v-else-if="!filteredSources.length" class="py-8 text-center text-sm text-ink-3">
          {{ t("没有匹配的来源规则") }}
        </p>
        <div v-else class="space-y-2">
          <button
            v-for="source in filteredSources"
            :key="sourceKey(source)"
            type="button"
            class="st-rule-source-option"
            :disabled="Boolean(parsingKey)"
            @click="startFromSource(source)"
          >
            <div class="flex min-w-0 flex-1 flex-col gap-1 text-left">
              <div class="flex flex-wrap items-center gap-2">
                <strong class="truncate text-sm text-ink">{{ source.label }}</strong>
                <span v-if="source.group" class="st-rule-chip">{{ source.group }}</span>
              </div>
              <span class="truncate text-[11px] text-ink-3 mono">
                {{ source.url }}
              </span>
            </div>
            <span class="shrink-0 text-xs text-ink-3">
              {{ parsingKey === sourceKey(source) ? t("正在解析...") : t("解析") }}
            </span>
          </button>
        </div>
        <div class="st-rule-source-url">
          <label class="st-label">{{ t("外部规则地址") }}</label>
          <div class="flex flex-col gap-2 sm:flex-row">
            <el-input
              v-model="sourceUrlInput"
              class="mono min-w-0 flex-1"
              :aria-label="t('外部规则地址')"
              placeholder="https://example.com/rules.ini"
              clearable
              @keydown.enter.prevent
            />
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              :loading="Boolean(parsingKey) && parsingKey === 'url:' + sourceUrlInput.trim()"
              :disabled="Boolean(parsingKey) || !sourceUrlInput.trim()"
              @click="startFromUrl"
            >
              {{ t("解析地址") }}
            </UiButton>
          </div>
          <p class="st-hint">{{ t("支持 Subconverter / ACL4SSR INI；服务端会在安全出站策略下读取该地址（单次超时 8 秒，失败自动重试 1 次，上限 2 MB）") }}</p>
        </div>
      </div>
      <template #footer>
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :disabled="Boolean(parsingKey)"
          @click="sourceDialogOpen = false"
        >
          {{ t("取消") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="publishDialogOpen"
      size="md"
      :title="t('发布规则')"
      :description="t('确认修改后为规则起一个新名称并发布到规则库；可选择同时加入规则配置（默认分组为 Subgate 规则）')"
      @update:open="(value) => !value && !publishing && (publishDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publishError" :title="publishError" type="error" :closable="false" show-icon />
        <div>
          <label class="st-label st-label--required">{{ t("规则名称") }}</label>
          <el-input
            v-model="publishForm.name"
            :aria-label="t('规则名称')"
            maxlength="200"
            :placeholder="t('输入新的规则名称')"
          />
        </div>
        <div>
          <label class="st-label">{{ t("规则说明") }}</label>
          <el-input
            v-model="publishForm.description"
            :aria-label="t('规则说明')"
            maxlength="240"
            :placeholder="t('规则说明（可选）')"
          />
        </div>
        <div
          class="st-rule-publish-switch flex items-start justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5"
        >
          <div>
            <p class="text-sm font-medium text-ink">{{ t("同时加入规则配置") }}</p>
            <p class="text-xs text-ink-3">
              {{ t("加入后可在公开页直接选择该规则，并在规则配置中调整分组、名称、标签与排序") }}
            </p>
          </div>
          <UiSwitch v-model="publishForm.addToPublicConfig" :label="t('同时加入规则配置')" />
        </div>
        <div v-if="publishForm.addToPublicConfig">
          <label class="st-label st-label--required">{{ t("规则配置分组") }}</label>
          <UiSelect
            v-model="publishForm.group"
            :options="publicGroupOptions"
            :aria-label="t('规则配置分组')"
          />
          <el-input
            v-if="publishForm.group === publicGroupCustomValue"
            v-model="publishForm.customGroup"
            class="mt-2"
            :aria-label="t('自定义分组名称')"
            :placeholder="t('输入新的规则配置分组名称')"
            maxlength="40"
          />
          <p class="st-hint">{{ t("默认放入 Subgate 分组；你也可以选择已有分组或新建自定义分组") }}</p>
        </div>
      </div>
      <template #footer>
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :disabled="publishing"
          @click="publishDialogOpen = false"
        >
          {{ t("取消") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" :loading="publishing" @click="submitPublish">
          <Send class="h-3.5 w-3.5" />
          {{ t("确认发布") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="publicDialogOpen"
      size="md"
      :title="t('规则配置分组')"
      :description="t('选择该规则在公开页使用的规则配置分组；分组会同步到规则配置')"
      @update:open="(value) => !value && !publicSaving && (publicDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publicError" :title="publicError" type="error" :closable="false" show-icon />
        <div class="break-all rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-3">
          <span class="mono">{{ publicUrl }}</span>
        </div>
        <div>
          <label class="st-label">{{ t("规则配置分组") }}</label>
          <UiSelect
            v-model="publicForm.group"
            :options="publicDialogOptions"
            :aria-label="t('规则配置分组')"
          />
          <el-input
            v-if="publicForm.group === publicGroupCustomValue"
            v-model="publicForm.customGroup"
            class="mt-2"
            :aria-label="t('自定义分组名称')"
            :placeholder="t('输入新的规则配置分组名称')"
            maxlength="40"
          />
        </div>
        <div v-if="publicGroups.length" class="flex flex-wrap items-center gap-2 text-xs text-ink-3">
          <span>{{ t("当前分组") }}：</span>
          <span v-for="group in publicGroups" :key="group" class="st-rule-public-chip">{{ group }}</span>
        </div>
      </div>
      <template #footer>
        <UiButton
          v-if="publicGroups.length"
          type="button"
          variant="quiet"
          size="sm"
          :disabled="publicSaving"
          @click="removeFromPublicConfig"
        >
          <Trash2 class="h-3.5 w-3.5" />
          {{ t("移出规则配置") }}
        </UiButton>
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :disabled="publicSaving"
          @click="publicDialogOpen = false"
        >
          {{ t("取消") }}
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :loading="publicSaving"
          @click="savePublicConfig"
        >
          <Save class="h-3.5 w-3.5" />
          {{ publicGroups.length ? t("更新规则配置") : t("加入规则配置") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="groupRemovalOpen"
      size="md"
      :title="
        pendingGroupRemoval
          ? t('删除策略组「{name}」？', { name: pendingGroupRemoval.name })
          : t('删除策略组')
      "
      :description="t('删除后会从规则定义、规则目标与其他策略组成员中清理该组；保存并发布后生效。')"
      @update:open="(value) => !value && closeGroupRemoval()"
    >
      <div v-if="pendingGroupRemoval && groupRemovalPlan" class="space-y-4">
        <div class="st-group-removal-impact">
          <p>
            {{
              t("引用规则 {entries} 条，其他分组成员引用 {members} 处。", {
                entries:
                  groupRemovalPlan.impact.entriesRetargeted +
                  groupRemovalPlan.impact.entriesRemoved,
                members: groupRemovalPlan.impact.membersRemoved,
              })
            }}
          </p>
          <p v-if="groupRemovalStrategy === 'retarget'" class="mt-1">
            {{
              t("规则目标将回退到「{target}」。", {
                target: groupRemovalPlan.impact.targets[pendingGroupRemoval.name] ?? "DIRECT",
              })
            }}
          </p>
        </div>
        <div class="st-group-removal-options" role="radiogroup" :aria-label="t('引用规则处理方式')">
          <button
            v-for="option in groupRemovalOptions"
            :key="option.value"
            type="button"
            class="st-group-removal-option"
            :class="{ 'is-active': groupRemovalStrategy === option.value }"
            role="radio"
            :aria-checked="groupRemovalStrategy === option.value"
            @click="groupRemovalStrategy = option.value"
          >
            <strong>{{ option.label }}</strong>
            <span>{{ option.description }}</span>
          </button>
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="closeGroupRemoval">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="button" variant="danger" size="sm" @click="confirmGroupRemoval">
          <Trash2 class="h-3.5 w-3.5" />
          {{ t("删除分组") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="confirmOpen"
      :title="confirmTitle"
      :message="confirmMessage"
      :confirm-label="confirmLabel"
      :tone="confirmTone"
      :loading="confirmLoading"
      @update:open="(value) => !value && closeConfirm()"
      @confirm="onConfirm"
    />
  </div>
</template>

<style scoped>
.st-rule-page {
  gap: 12px;
}
.st-rule-tab-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-rule-page .st-settings-section-head {
  flex-wrap: wrap;
  align-items: flex-start;
}
.st-rule-route-result.is-invalid {
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
  background: var(--st-danger-soft);
}
.st-rule-card {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  padding: 14px;
}
.st-rule-card-main {
  min-width: 0;
  flex: 1 1 320px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.st-rule-name {
  font-size: 15px;
  font-weight: 600;
  color: var(--st-ink);
  overflow-wrap: anywhere;
}
.st-rule-desc {
  font-size: 13px;
  color: var(--st-ink-2);
  overflow-wrap: anywhere;
}
.st-rule-meta {
  font-size: 12px;
  color: var(--st-ink-3);
  overflow-wrap: anywhere;
}
.st-rule-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 2px;
}
.st-rule-chip {
  display: inline-flex;
  align-items: center;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg-soft);
  padding: 1px 6px;
  font-size: 11px;
  color: var(--st-ink-3);
  max-width: 100%;
  overflow-wrap: anywhere;
}
.st-rule-badge {
  display: inline-flex;
  align-items: center;
  border: 1px solid transparent;
  border-radius: 999px;
  padding: 1px 8px;
  font-size: 11px;
  line-height: 18px;
  white-space: nowrap;
}
.st-rule-badge--ok {
  border-color: color-mix(in srgb, var(--st-ok) 30%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-rule-badge--draft {
  border-color: color-mix(in srgb, var(--st-warn) 30%, transparent);
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-rule-badge--warn {
  border-color: color-mix(in srgb, var(--st-warn) 30%, transparent);
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-rule-badge--source {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}
.st-rule-badge--public {
  border-color: color-mix(in srgb, var(--st-teal, #0d9488) 32%, transparent);
  background: color-mix(in srgb, var(--st-teal, #0d9488) 12%, transparent);
  color: var(--st-teal, #0d9488);
}
.st-rule-badge--muted {
  border-color: var(--st-line);
  background: transparent;
  color: var(--st-ink-3);
}
.st-rule-badge--url {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-rule-badge--inline {
  border-color: color-mix(in srgb, var(--st-teal, #0d9488) 32%, transparent);
  background: color-mix(in srgb, var(--st-teal, #0d9488) 12%, transparent);
  color: var(--st-teal, #0d9488);
}
.st-rule-badge--dynamic {
  border-color: color-mix(in srgb, var(--st-violet, #7c3aed) 32%, transparent);
  background: color-mix(in srgb, var(--st-violet, #7c3aed) 12%, transparent);
  color: var(--st-violet, #7c3aed);
}
.st-rule-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.st-rule-public-info {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-rule-public-info-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.st-rule-public-url-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: 1 1 220px;
  min-width: 0;
}
.st-rule-public-url-row .mono {
  flex: 1;
  min-width: 0;
}
.st-rule-public-copy {
  flex: none;
}
.st-rule-workspace-head {
  display: flex;
  flex-direction: column;
}
.st-rule-name-input {
  width: min(320px, 100%);
}
.st-rule-workspace-title {
  font-size: 17px;
  font-weight: 600;
  color: var(--st-ink);
  overflow-wrap: anywhere;
}
.st-rule-mode-switch {
  display: inline-flex;
  align-items: center;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
  padding: 2px;
  gap: 2px;
}
.st-rule-mode-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  padding: 4px 8px;
  font-size: 12px;
  color: var(--st-ink-3);
  cursor: pointer;
  min-height: 28px;
}
.st-rule-mode-btn.active {
  background: var(--st-bg);
  color: var(--st-ink);
  box-shadow: 0 1px 2px rgba(15, 23, 42, 0.08);
}
.st-rule-mode-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.st-rule-count-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px;
  height: 18px;
  border-radius: 999px;
  padding: 0 5px;
  font-size: 11px;
  line-height: 1;
}
.st-rule-count-badge--err {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-rule-count-badge--warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-rule-public-chip {
  display: inline-flex;
  border-radius: 6px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  padding: 1px 6px;
  color: var(--st-ink-2);
}
.st-rule-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  border-bottom: 1px solid var(--st-line);
}
.st-rule-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  padding: 8px 12px;
  font-size: 13px;
  color: var(--st-ink-3);
  cursor: pointer;
  min-height: 36px;
}
.st-rule-tab:hover {
  color: var(--st-ink);
}
.st-rule-tab.active {
  border-bottom-color: var(--st-brand);
  color: var(--st-brand-text);
  font-weight: 600;
}
.st-rule-tab-badge {
  border-radius: 6px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  padding: 0 5px;
  font-size: 10px;
  line-height: 16px;
  color: var(--st-ink-3);
}
.st-rule-tab-badge--dynamic {
  border-color: color-mix(in srgb, var(--st-violet, #7c3aed) 32%, transparent);
  color: var(--st-violet, #7c3aed);
}
.st-rule-entry-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-rule-entry {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 10px;
}
.st-rule-entry--disabled {
  opacity: 0.65;
}
.st-rule-entry--invalid {
  border-color: color-mix(in srgb, var(--st-danger) 45%, var(--st-line));
}
.st-rule-entry-head {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}
.st-rule-entry-order {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding-top: 2px;
  flex: none;
}
.st-rule-entry-kind {
  flex: none;
  margin-top: 4px;
}
.st-rule-entry-index {
  font-size: 11px;
  color: var(--st-ink-3);
  min-width: 18px;
  text-align: center;
}
.st-rule-entry-value {
  flex: 1 1 220px;
  min-width: 0;
  max-width: 100%;
}
.st-rule-entry-target {
  width: min(190px, 100%);
  flex: none;
}
.st-rule-entry-toggle {
  flex: none;
  margin-top: 2px;
}
.st-rule-entry-delete {
  flex: none;
}
.st-rule-entry-error {
  margin-top: 6px;
}
.st-rule-group {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 10px;
  min-width: 0;
}
.st-rule-group-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
  overflow-wrap: anywhere;
}
.st-rule-validation-summary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  padding: 12px;
  color: var(--st-ink-2);
}
.st-rule-validation-summary.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 32%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-rule-validation-summary.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, transparent);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-rule-issue {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 10px;
}
.st-rule-issue--error {
  border-left: 3px solid var(--st-danger);
}
.st-rule-issue--warning {
  border-left: 3px solid var(--st-warn);
}
.st-rule-preview-block {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 12px;
}
.st-rule-sample {
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg-soft);
  padding: 2px 7px;
  font-size: 11px;
  color: var(--st-ink-2);
  cursor: pointer;
}
.st-rule-sample:hover {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
}
.st-rule-route-result {
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
  padding: 8px 10px;
  color: var(--st-ink-2);
}
.st-rule-route-result.is-matched {
  border-color: color-mix(in srgb, var(--st-ok) 32%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-rule-client-rules {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  overflow: hidden;
  max-height: 420px;
  overflow-y: auto;
}
.st-rule-client-rule {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border-bottom: 1px solid var(--st-line);
  font-size: 12px;
}
.st-rule-client-rule:last-child {
  border-bottom: 0;
}
.st-rule-client-index {
  width: 24px;
  flex: none;
  text-align: right;
  font-size: 11px;
  color: var(--st-ink-3);
}
.st-rule-client-target {
  flex: none;
  max-width: 42%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--st-ink-2);
  font-weight: 500;
}
.st-rule-source-option {
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 10px 12px;
  cursor: pointer;
  text-align: left;
}
.st-rule-source-option:hover:not(:disabled) {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}
.st-rule-source-url {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 12px;
  border-top: 1px solid var(--st-line);
}
.st-rule-source-option:disabled {
  opacity: 0.7;
  cursor: wait;
}
@media (max-width: 639px) {
  .st-rule-card {
    padding: 12px;
  }
  .st-rule-library-toolbar {
    gap: 8px;
  }
  .st-rule-library-toolbar > div:first-child {
    display: contents;
  }
  .st-rule-library-search {
    flex: 1 1 100%;
    min-width: 0 !important;
  }
  .st-rule-library-filters {
    flex: 1 1 auto;
    flex-wrap: nowrap;
    min-width: 0;
  }
  .st-rule-library-filters > * {
    flex: 1 1 0;
    min-width: 0;
    margin: 0;
    padding-left: 6px;
    padding-right: 6px;
  }
  .st-rule-refresh-btn.el-button {
    flex: none;
    width: 36px;
    min-width: 36px;
    height: 36px;
    padding: 0;
    margin: 0;
  }
  .st-rule-refresh-label {
    display: none;
  }
  .st-rule-actions {
    width: 100%;
  }
  .st-rule-card .st-rule-actions .el-button.st-btn {
    min-height: 36px;
    margin: 0;
  }

  .st-rule-workspace-head {
    padding: 12px !important;
  }
  .st-rule-workspace-top {
    gap: 10px;
  }
  .st-rule-workspace-id {
    gap: 6px;
  }
  .st-rule-name-input {
    width: 100%;
  }
  .st-rule-head-actions {
    width: 100%;
    gap: 8px;
    align-items: center;
  }
  .st-rule-head-actions .st-rule-head-dup {
    display: none;
  }
  .st-rule-head-actions .st-rule-mode-switch {
    flex: none;
  }
  .st-rule-head-actions .st-rule-mode-btn {
    min-height: 34px;
    padding: 6px 7px;
  }
  .st-rule-head-actions .st-rule-head-inspect {
    flex: none;
    min-height: 36px;
    margin: 0;
    padding: 0 8px;
  }
  .st-rule-head-actions .st-rule-head-delete {
    flex: none;
    width: 34px;
    min-height: 36px;
    padding: 0;
    margin: 0 0 0 auto;
  }
  .st-rule-head-actions .st-rule-head-save,
  .st-rule-head-actions .st-rule-head-primary {
    flex: 1 1 calc(50% - 8px);
    min-width: 0;
    min-height: 40px;
    margin: 0;
    padding: 0 8px;
  }
  .st-rule-head-actions .st-rule-head-save {
    order: 3;
  }
  .st-rule-head-actions .st-rule-head-primary {
    order: 4;
  }

  .st-rule-public-info {
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
    padding: 8px 10px;
  }
  .st-rule-public-info-head {
    gap: 6px;
  }
  .st-rule-public-url-row {
    flex: none;
    align-items: flex-start;
  }
  .st-rule-public-url-row .mono {
    font-size: 11px;
    line-height: 1.45;
  }
  .st-rule-public-copy.el-button {
    flex: none;
    width: 32px;
    height: 32px;
    padding: 0;
    margin: 0;
  }

  .st-rule-tabs {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px;
    border-bottom: 0;
  }
  .st-rule-tab {
    justify-content: center;
    padding: 8px;
    min-height: 38px;
    border: 1px solid var(--st-line);
    border-radius: 8px;
    background: var(--st-bg-soft);
    color: var(--st-ink-2);
    font-size: 12.5px;
  }
  .st-rule-tab:hover {
    color: var(--st-ink);
  }
  .st-rule-tab.active {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }

  .st-rule-entry-list {
    gap: 0;
    border: 1px solid var(--st-line);
    border-radius: 10px;
    background: var(--st-bg);
    overflow: hidden;
  }
  .st-rule-entry {
    border: 0;
    border-radius: 0;
    border-bottom: 1px solid var(--st-line);
    padding: 10px;
  }
  .st-rule-entry:last-child {
    border-bottom: 0;
  }
  .st-rule-entry--invalid {
    box-shadow: inset 3px 0 0 var(--st-danger);
  }
  .st-rule-entry-head {
    display: grid;
    grid-template-columns: auto auto minmax(0, 1fr) auto auto;
    grid-template-areas:
      "order kind . toggle delete"
      "value value value value value"
      "target target target target target";
    align-items: center;
    gap: 5px;
  }
  .st-rule-entry-order {
    grid-area: order;
    flex-direction: row;
    align-items: center;
    padding-top: 0;
    gap: 2px;
  }
  .st-rule-entry-order .el-button.st-btn {
    width: 32px;
    min-width: 32px;
    height: 32px;
    padding: 0;
    margin: 0;
  }
  .st-rule-entry-kind {
    grid-area: kind;
    margin-top: 0;
    padding: 1px 5px;
  }
  .st-rule-entry-value {
    grid-area: value;
    width: 100%;
    min-width: 0;
    max-width: 100%;
  }
  .st-rule-entry-target {
    grid-area: target;
    width: 100%;
    min-width: 0;
  }
  .st-rule-entry-toggle {
    grid-area: toggle;
    margin-top: 0;
  }
  .st-rule-entry-delete {
    grid-area: delete;
  }
  .st-rule-entry-delete.el-button.st-btn {
    width: 34px;
    height: 34px;
    padding: 0;
    margin: 0;
  }
  .st-rule-entry-error {
    margin-top: 6px;
  }

  .st-rule-group-grid {
    gap: 0 !important;
  }
  .st-rule-group-grid .st-rule-group {
    border: 0;
    border-radius: 0;
    background: transparent;
    padding: 10px 0;
    border-bottom: 1px solid var(--st-line);
  }
  .st-rule-group-grid .st-rule-group:first-child {
    padding-top: 0;
  }
  .st-rule-group-grid .st-rule-group:last-child {
    border-bottom: 0;
    padding-bottom: 0;
  }

  .st-rule-client-rule {
    flex-wrap: wrap;
  }
  .st-rule-client-target {
    max-width: 100%;
  }
}

.st-rule-group-del {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  transition:
    background-color 0.16s var(--st-ease),
    color 0.16s var(--st-ease);
}

.st-rule-group-del:hover {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-group-removal-impact {
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-soft);
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.6;
}

.st-group-removal-options {
  display: grid;
  gap: 8px;
}

.st-group-removal-option {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition:
    border-color 0.18s var(--st-ease),
    background-color 0.18s var(--st-ease),
    box-shadow 0.18s var(--st-ease);
}

.st-group-removal-option strong {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 650;
}

.st-group-removal-option span {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
}

.st-group-removal-option.is-active {
  border-color: var(--st-brand);
  background: color-mix(in srgb, var(--st-brand) 7%, var(--st-bg));
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--st-brand) 12%, transparent);
}

@media (max-width: 639px) {
  .st-rule-group-del {
    width: 34px;
    height: 34px;
  }
}
</style>
