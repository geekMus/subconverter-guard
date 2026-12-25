<script setup lang="ts">
import { t } from "@shared/i18n";
import { stableSerialize } from "../composables/useDraft";
import type {
  DynamicRule,
  RuleDetail,
  RuleDraftInput,
  RuleEntrySpec,
  RuleGroupSpec,
  RuleInspection,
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
  ArrowLeft,
  CheckCircle2,
  Copy,
  Eye,
  FileText,
  Globe,
  Lock,
  PanelRightClose,
  PanelRightOpen,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  ScanSearch,
  Search,
  Send,
  Sparkles,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import { planGroupRemoval, type GroupRemovalStrategy } from "../ruleGroups";
import { ruleStatusLabel } from "../ruleCenterUi";
import {
  BUILTIN_GROUP_TARGETS,
  cloneData,
  computeRuleDiff,
  createEmptyEntry,
  insertEntriesBeforeFinal,
  renameGroupInSpec,
  type RuleDiffItem,
  type RuleDraftSnapshot,
  type RuleForkPayload,
} from "./rule-manager/ruleStudio";
import RuleDiagnosticsPanel from "./rule-manager/RuleDiagnosticsPanel.vue";
import RuleDynamicDrawer from "./rule-manager/RuleDynamicDrawer.vue";
import RuleEntryTable from "./rule-manager/RuleEntryTable.vue";
import RuleGroupSidebar, { type GroupFilterKey } from "./rule-manager/RuleGroupSidebar.vue";
import RuleInspectReportDialog from "./rule-inspect/RuleInspectReportDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    pendingFork?: RuleForkPayload | null;
  }>(),
  { pendingFork: null },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openInspect: [ruleId: string];
  openPublic: [];
  forkConsumed: [];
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

type ViewMode = "library" | "workspace";
type MobilePane = "rules" | "groups" | "dynamic" | "diag";

const view = ref<ViewMode>("library");
const mobilePane = ref<MobilePane>("rules");
const diagOpen = ref(true);
const dynamicDrawerOpen = ref(false);
const selectedGroupFilter = ref<GroupFilterKey>("__all__");
const highlightedEntryId = ref("");
const pendingFocusEntryId = ref("");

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
  const draftCount = rules.value.filter((rule) => rule.status !== "published").length;
  const exposed = rules.value.filter((rule) => rule.publicGroups.length > 0).length;
  return { total: rules.value.length, published, draft: draftCount, exposed };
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
    // ignore fallback error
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
    // fallback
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
  emit("notify", ok ? t("已复制规则地址") : t("复制失败，请手动复制"), ok ? "ok" : "err");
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
    [source.label, source.group, source.url].join(" ").toLowerCase().includes(query),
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
// Workspace draft
// ---------------------------------------------------------------------------

const readOnlyMode = ref(false);
const draft = ref<RuleDraft>(emptyDraft());
const savedSnapshot = ref<RuleDraftSnapshot | null>(null);
const savedSignature = ref("");
const publicGroups = ref<string[]>([]);
const publicUrl = ref("");
const errorsName = ref("");
const savingDraft = ref(false);
const savingError = ref("");

function emptyDraft(): RuleDraft {
  return {
    id: "",
    name: "",
    description: "",
    status: "draft",
    source: { kind: "manual", label: "", group: "", url: "" },
    spec: {
      entries: [],
      groups: [],
      options: { enableRuleGenerator: true, overwriteOriginalRules: true, clashRuleBase: "", extraLines: [] },
    },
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

function makeSnapshot(d: RuleDraft): RuleDraftSnapshot {
  return cloneData({
    name: d.name,
    description: d.description,
    spec: d.spec,
    profile: d.profile,
  });
}

function applySnapshot(snap: RuleDraftSnapshot) {
  draft.value.name = snap.name;
  draft.value.description = snap.description;
  draft.value.spec = cloneData(snap.spec);
  draft.value.profile = cloneData(snap.profile);
}

function detailToDraft(detail: DynamicRule | RuleDetail): RuleDraft {
  return cloneData({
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
    source: cloneData(current.source),
    spec: cloneData(current.spec),
    profile: cloneData(current.profile),
  };
}

const currentRuleId = computed(() => draft.value.id || "");
const isPublished = computed(() => draft.value.status === "published");
const workspaceDirty = ref(false);
let dirtyTimer: ReturnType<typeof setTimeout> | null = null;

function recomputeDirtyNow() {
  if (dirtyTimer) {
    clearTimeout(dirtyTimer);
    dirtyTimer = null;
  }
  workspaceDirty.value =
    view.value === "workspace" &&
    !readOnlyMode.value &&
    stableSerialize(draft.value) !== savedSignature.value;
}

function scheduleDirtyCheck() {
  if (view.value !== "workspace" || readOnlyMode.value) {
    workspaceDirty.value = false;
    return;
  }
  if (dirtyTimer) clearTimeout(dirtyTimer);
  dirtyTimer = setTimeout(() => {
    dirtyTimer = null;
    recomputeDirtyNow();
  }, 180);
}

const diffSummary = computed(() => {
  if (view.value !== "workspace" || !workspaceDirty.value) {
    return { items: [], addedCount: 0, removedCount: 0, modifiedCount: 0 };
  }
  return computeRuleDiff(savedSnapshot.value, draft.value);
});

const targetOptions = computed(() => {
  const seen = new Set<string>();
  const out: Array<{ label: string; value: string }> = [];
  for (const group of draft.value.spec.groups) {
    const name = group.name.trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push({ label: name, value: name });
  }
  for (const builtin of BUILTIN_GROUP_TARGETS) {
    if (seen.has(builtin)) continue;
    seen.add(builtin);
    out.push({ label: builtin, value: builtin });
  }
  return out;
});

function applyBaseline() {
  savedSnapshot.value = makeSnapshot(draft.value);
  savedSignature.value = stableSerialize(draft.value);
  workspaceDirty.value = false;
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
    name: response.source.label || "",
    description: "",
    status: "draft",
    source: cloneData(response.source),
    spec: cloneData(response.spec),
    profile: cloneData(response.profile),
    createdAt: 0,
    updatedAt: 0,
    publishedAt: null,
  };
  publicGroups.value = [];
  publicUrl.value = "";
  readOnlyMode.value = false;
  selectedGroupFilter.value = "__all__";
  mobilePane.value = "rules";
  validation.value = response.validation ?? null;
  preview.value = null;
  errorsName.value = "";
  savingError.value = "";
  applyBaseline();
  view.value = "workspace";
  void runValidate();
}

async function openRule(rule: RuleSummary, readOnly = false) {
  try {
    const detail = await api.ruleDetail(rule.id);
    setDetail(detail);
    readOnlyMode.value = readOnly;
    selectedGroupFilter.value = "__all__";
    mobilePane.value = "rules";
    validation.value = null;
    preview.value = null;
    errorsName.value = "";
    savingError.value = "";
    view.value = "workspace";
    void runValidate();
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
  }
}

function openRuleForPublish(rule: RuleSummary) {
  void openRule(rule, false).then(() => {
    if (view.value === "workspace") void openPublishDialog();
  });
}

function enterReadOnly() {
  recomputeDirtyNow();
  if (workspaceDirty.value) return;
  readOnlyMode.value = true;
}

function enterEditMode() {
  readOnlyMode.value = false;
  recomputeDirtyNow();
}

function revertDraft() {
  if (!savedSnapshot.value) return;
  applySnapshot(savedSnapshot.value);
  workspaceDirty.value = false;
  scheduleValidate(180);
}

function revertAllDiff() {
  if (readOnlyMode.value || !savedSnapshot.value) return;
  revertDraft();
  emit("notify", t("已撤销全部变更"), "ok");
}

function revertDiffItem(item: RuleDiffItem) {
  if (readOnlyMode.value || !savedSnapshot.value) return;
  const base = savedSnapshot.value;
  const target = item.revertTarget;
  if (target.type === "name") {
    draft.value.name = base.name;
  } else if (target.type === "entry") {
    const baseIdx = base.spec.entries.findIndex((e) => e.id === target.entryId);
    const currIdx = draft.value.spec.entries.findIndex((e) => e.id === target.entryId);
    if (baseIdx < 0) {
      if (currIdx >= 0) draft.value.spec.entries.splice(currIdx, 1);
    } else if (currIdx < 0) {
      const insertAt = Math.min(baseIdx, draft.value.spec.entries.length);
      draft.value.spec.entries.splice(insertAt, 0, cloneData(base.spec.entries[baseIdx]!));
    } else {
      draft.value.spec.entries[currIdx] = cloneData(base.spec.entries[baseIdx]!);
    }
  } else if (target.type === "group") {
    const baseIdx = base.spec.groups.findIndex((g) => g.name === target.groupName);
    const currIdx = draft.value.spec.groups.findIndex((g) => g.name === target.groupName);
    if (baseIdx < 0) {
      if (currIdx >= 0) draft.value.spec.groups.splice(currIdx, 1);
      if (selectedGroupFilter.value === target.groupName) selectedGroupFilter.value = "__all__";
    } else if (currIdx < 0) {
      const insertAt = Math.min(baseIdx, draft.value.spec.groups.length);
      draft.value.spec.groups.splice(insertAt, 0, cloneData(base.spec.groups[baseIdx]!));
    } else {
      draft.value.spec.groups[currIdx] = cloneData(base.spec.groups[baseIdx]!);
    }
  } else if (target.type === "extraRules") {
    draft.value.profile.extraRules = [...base.profile.extraRules];
  } else if (target.type === "profile") {
    const currentExtra = [...draft.value.profile.extraRules];
    draft.value.profile = {
      ...cloneData(base.profile),
      extraRules: currentExtra,
    };
  }
  recomputeDirtyNow();
  scheduleValidate(180);
  emit("notify", t("已撤销该项变更"), "ok");
}

function locateEntryById(entryId: string) {
  selectedGroupFilter.value = "__all__";
  mobilePane.value = "rules";
  flashHighlight(entryId);
}

function requestBackToLibrary() {
  recomputeDirtyNow();
  if (!workspaceDirty.value) {
    view.value = "library";
    return;
  }
  askConfirm(
    t("放弃未保存的修改？"),
    t("返回规则库将丢失当前草稿中未保存的修改。"),
    t("放弃修改"),
    () => {
      view.value = "library";
    },
    "danger",
  );
}

// ---------------------------------------------------------------------------
// Fork integration from Rule Inspect
// ---------------------------------------------------------------------------

async function handleIncomingFork(payload: RuleForkPayload) {
  emit("forkConsumed");
  try {
    if (payload.kind === "rule" && payload.ruleId) {
      const detail = await api.ruleDetail(payload.ruleId);
      setDetail(detail);
      readOnlyMode.value = false;
      selectedGroupFilter.value = "__all__";
      mobilePane.value = "rules";
      view.value = "workspace";
      void runValidate();
      emit("notify", t("已打开规则进入编辑"), "ok");
      return;
    }
    const response = await api.parseRuleSource({
      kind: payload.kind,
      label: payload.name || "",
      url: payload.url || "",
      content: payload.content,
    });
    enterNewDraft(response);
    emit("notify", t("已从检验报告派生规则草稿"), "ok");
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
  }
}

watch(
  () => props.pendingFork,
  (fork) => {
    if (fork) void handleIncomingFork(fork);
  },
  { immediate: true },
);

// ---------------------------------------------------------------------------
// Validation & preview
// ---------------------------------------------------------------------------

const validation = ref<RuleValidation | null>(null);
const validating = ref(false);
const validationError = ref("");
const preview = ref<RulePreview | null>(null);
const previewLoading = ref(false);
const routeTesting = ref(false);
const routeTestInput = ref("");

let validateSeq = 0;
let previewSeq = 0;
let validateTimer: ReturnType<typeof setTimeout> | null = null;

const issues = computed<RuleIssue[]>(() => validation.value?.issues ?? []);
const errorCount = computed(() => issues.value.filter((i) => i.severity === "error").length);

async function runValidate() {
  if (view.value !== "workspace") return;
  const seq = ++validateSeq;
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name: draft.value.name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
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

function cancelScheduledValidate() {
  if (validateTimer) {
    clearTimeout(validateTimer);
    validateTimer = null;
  }
}

function scheduleValidate(delay = 350) {
  if (view.value !== "workspace") return;
  cancelScheduledValidate();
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
  try {
    const result = await api.previewRule({
      name: draft.value.name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
      routeTest: routeTestInput.value.trim() || undefined,
    });
    if (seq !== previewSeq) return;
    preview.value = result;
    if (result.validation) validation.value = result.validation;
  } catch (err) {
    if (seq === previewSeq) {
      emit("notify", err instanceof Error ? err.message : t("未知错误"), "err");
    }
  } finally {
    if (seq === previewSeq) {
      previewLoading.value = false;
      routeTesting.value = false;
    }
  }
}

function runRouteTest() {
  if (routeTesting.value) return;
  void fetchPreview({ routeTest: true });
}

function flashHighlight(entryId: string) {
  highlightedEntryId.value = "";
  requestAnimationFrame(() => {
    highlightedEntryId.value = entryId;
    setTimeout(() => {
      if (highlightedEntryId.value === entryId) highlightedEntryId.value = "";
    }, 2400);
  });
}

function locateIssue(issue: RuleIssue) {
  if (issue.field === "profile" || issue.field === "extraRules") {
    if (issue.field === "extraRules") {
      selectedGroupFilter.value = "__extra__";
      mobilePane.value = "rules";
    } else {
      dynamicDrawerOpen.value = true;
    }
    return;
  }
  if (issue.entryId) {
    selectedGroupFilter.value = "__all__";
    mobilePane.value = "rules";
    flashHighlight(issue.entryId);
  }
}

function locateRuleValue(ruleValue: string) {
  const normalized = ruleValue.trim().toLowerCase();
  const matched = draft.value.spec.entries.find(
    (entry) => entry.value.trim().toLowerCase() === normalized || normalized.startsWith(entry.value.trim().toLowerCase()),
  );
  if (matched) {
    selectedGroupFilter.value = "__all__";
    mobilePane.value = "rules";
    flashHighlight(matched.id);
  } else {
    selectedGroupFilter.value = "__extra__";
    mobilePane.value = "rules";
  }
}

async function copyRenderedIni() {
  if (!preview.value?.renderedIni) {
    await fetchPreview();
  }
  if (!preview.value?.renderedIni) return;
  const ok = await copyText(preview.value.renderedIni);
  emit("notify", ok ? t("已复制 INI 内容") : t("复制失败，请手动复制"), ok ? "ok" : "err");
}

watch(
  draft,
  () => {
    if (view.value !== "workspace") return;
    scheduleDirtyCheck();
  },
  { deep: true },
);

// ---------------------------------------------------------------------------
// Entry & group mutations
// ---------------------------------------------------------------------------

function onAddEntry(kind: "inline" | "url" | "final", target?: string) {
  if (readOnlyMode.value) return;
  cancelScheduledValidate();
  const resolvedTarget = target || draft.value.spec.groups[0]?.name || "DIRECT";
  if (kind === "final") {
    const entry = createEmptyEntry("inline", resolvedTarget);
    entry.value = "FINAL";
    draft.value.spec.entries.push(entry);
    flashHighlight(entry.id);
    scheduleValidate(180);
    return;
  }
  const entry = createEmptyEntry(kind, resolvedTarget);
  // Insert single manually added rules at the top so the new card appears
  // immediately in front of the user (and has top priority in Clash matching).
  draft.value.spec.entries.unshift(entry);
  flashHighlight(entry.id);
  pendingFocusEntryId.value = entry.id;
}

function onRemoveEntry(index: number) {
  if (readOnlyMode.value) return;
  draft.value.spec.entries.splice(index, 1);
  scheduleValidate(180);
}

function onMoveEntry(fromIndex: number, toIndex: number) {
  if (readOnlyMode.value) return;
  const list = draft.value.spec.entries;
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length) return;
  const [moved] = list.splice(fromIndex, 1);
  if (moved) list.splice(toIndex, 0, moved);
  scheduleValidate(180);
}

function onUpdateEntry(index: number, patch: Partial<RuleEntrySpec>) {
  if (readOnlyMode.value) return;
  const entry = draft.value.spec.entries[index];
  if (!entry) return;
  const isDiscrete = patch.enabled !== undefined || patch.target !== undefined;
  Object.assign(entry, patch);
  if (isDiscrete) {
    scheduleValidate(180);
  }
}

function onBulkInsert(incoming: RuleEntrySpec[]) {
  if (readOnlyMode.value || !incoming.length) return;
  insertEntriesBeforeFinal(draft.value.spec.entries, incoming);
  if (incoming[0]) flashHighlight(incoming[0].id);
  emit("notify", t("已插入 {count} 条规则", { count: incoming.length }), "ok");
  scheduleValidate(180);
}

function onBatchTarget(ids: string[], target: string) {
  if (readOnlyMode.value || !ids.length) return;
  const set = new Set(ids);
  for (const entry of draft.value.spec.entries) {
    if (set.has(entry.id)) entry.target = target;
  }
  emit("notify", t("已批量修改 {count} 条规则的目标分组", { count: ids.length }), "ok");
  scheduleValidate(180);
}

function onBatchEnable(ids: string[], enabled: boolean) {
  if (readOnlyMode.value || !ids.length) return;
  const set = new Set(ids);
  for (const entry of draft.value.spec.entries) {
    if (set.has(entry.id)) entry.enabled = enabled;
  }
  scheduleValidate(180);
}

function onBatchDelete(ids: string[]) {
  if (readOnlyMode.value || !ids.length) return;
  const set = new Set(ids);
  draft.value.spec.entries = draft.value.spec.entries.filter((entry) => !set.has(entry.id));
  emit("notify", t("已删除 {count} 条规则", { count: ids.length }), "ok");
  scheduleValidate(180);
}

function onUpdateExtraRules(rulesList: string[]) {
  if (readOnlyMode.value) return;
  draft.value.profile.extraRules = rulesList;
}

function onCreateGroup(group: RuleGroupSpec) {
  if (readOnlyMode.value) return;
  draft.value.spec.groups.push(group);
  selectedGroupFilter.value = group.name;
  emit("notify", t("已新建策略组「{name}」", { name: group.name }), "ok");
  scheduleValidate(180);
}

function onUpdateGroup(oldName: string, updated: RuleGroupSpec) {
  if (readOnlyMode.value) return;
  let spec = draft.value.spec;
  if (oldName !== updated.name) {
    spec = renameGroupInSpec(spec, oldName, updated.name);
    if (selectedGroupFilter.value === oldName) {
      selectedGroupFilter.value = updated.name;
    }
  }
  const idx = spec.groups.findIndex((g) => g.name === updated.name || g.name === oldName);
  if (idx >= 0) spec.groups[idx] = updated;
  draft.value.spec = spec;
  emit("notify", t("已更新策略组「{name}」", { name: updated.name }), "ok");
  scheduleValidate(180);
}

function onMoveGroup(fromIndex: number, toIndex: number) {
  if (readOnlyMode.value) return;
  const list = draft.value.spec.groups;
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length || fromIndex === toIndex) return;
  const [moved] = list.splice(fromIndex, 1);
  if (moved) list.splice(toIndex, 0, moved);
  scheduleValidate(180);
}

const groupRemovalOpen = ref(false);
const pendingGroupRemoval = ref<RuleGroupSpec | null>(null);
const groupRemovalStrategy = ref<GroupRemovalStrategy>("retarget");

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
  const plan = planGroupRemoval(draft.value.spec, [group.name], groupRemovalStrategy.value);
  draft.value.spec = plan.spec;
  if (selectedGroupFilter.value === group.name) selectedGroupFilter.value = "__all__";
  const entriesChanged = plan.impact.entriesRetargeted + plan.impact.entriesRemoved;
  emit(
    "notify",
    t("已删除策略组「{name}」：调整 {entries} 条规则，清理 {members} 处成员引用", {
      name: group.name,
      entries: entriesChanged,
      members: plan.impact.membersRemoved,
    }),
    "ok",
  );
  closeGroupRemoval();
  scheduleValidate(180);
}

// ---------------------------------------------------------------------------
// Save / publish / public config / delete
// ---------------------------------------------------------------------------

async function saveDraft(): Promise<RuleDetail | null> {
  if (savingDraft.value || readOnlyMode.value) return null;
  if (!draft.value.name.trim()) {
    errorsName.value = t("请填写规则名称");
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
    emit("notify", isPublished.value ? t("规则已保存") : t("草稿已保存"), "ok");
    void runValidate();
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
  } catch {
    // ignore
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

async function runValidationBlocking(nameOverride?: string): Promise<RuleValidation> {
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name: nameOverride ?? draft.value.name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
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
    diagOpen.value = true;
    mobilePane.value = "diag";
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
      publishForm.addToPublicConfig ? t("规则已发布并加入规则配置") : t("规则已发布"),
      "ok",
    );
    void loadRules();
  } catch (err) {
    publishError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    publishing.value = false;
  }
}

const publicDialogOpen = ref(false);
const publicError = ref("");
const publicSaving = ref(false);
const publicForm = reactive({ group: "", customGroup: "" });

async function openPublicDialog() {
  if (!currentRuleId.value || !isPublished.value) return;
  publicError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const current = publicGroups.value[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
  publicForm.group = current || publicGroupCustomValue;
  publicForm.customGroup = "";
  publicDialogOpen.value = true;
}

async function savePublicConfig() {
  if (publicSaving.value || !currentRuleId.value) return;
  publicError.value = "";
  const group =
    publicForm.group === publicGroupCustomValue
      ? publicForm.customGroup.trim()
      : publicForm.group.trim();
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

// ---------------------------------------------------------------------------
// Confirm dialog & actions
// ---------------------------------------------------------------------------

const confirmOpen = ref(false);
const confirmTitle = ref("");
const confirmMessage = ref("");
const confirmLabel = ref("");
const confirmTone = ref<"primary" | "danger">("danger");
const confirmLoading = ref(false);
let confirmAction: (() => void | Promise<void>) | null = null;

function askConfirm(
  title: string,
  message: string,
  label: string,
  action: () => void | Promise<void>,
  tone: "primary" | "danger" = "danger",
) {
  confirmTitle.value = title;
  confirmMessage.value = message;
  confirmLabel.value = label;
  confirmTone.value = tone;
  confirmAction = action;
  confirmOpen.value = true;
}

async function onConfirm() {
  if (!confirmAction || confirmLoading.value) return;
  confirmLoading.value = true;
  try {
    await confirmAction();
    confirmOpen.value = false;
  } finally {
    confirmLoading.value = false;
  }
}

function closeConfirm() {
  confirmOpen.value = false;
  confirmAction = null;
}

const PRESET_RULE_ID = "subgate-default";
const restoringPreset = ref(false);
const hasPresetRule = computed(() => rules.value.some((rule) => rule.id === PRESET_RULE_ID));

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

const inspectReport = ref<RuleInspection | null>(null);
const inspectReportOpen = ref(false);
const inspectingKey = ref("");

async function inspectCurrent() {
  if (inspectingKey.value) return;
  inspectingKey.value = "__current__";
  try {
    if (currentRuleId.value && !workspaceDirty.value) {
      inspectReport.value = await api.inspectRule({ ruleId: currentRuleId.value });
    } else {
      const prev = await api.previewRule({
        name: draft.value.name,
        spec: cloneData(draft.value.spec),
        profile: cloneData(draft.value.profile),
      });
      preview.value = prev;
      inspectReport.value = await api.inspectRule({
        content: prev.renderedIni,
        name: draft.value.name.trim() || undefined,
      });
    }
    inspectReportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    emit("notify", t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    inspectingKey.value = "";
  }
}

async function inspectRule(rule: RuleSummary) {
  if (inspectingKey.value) return;
  inspectingKey.value = rule.id;
  try {
    inspectReport.value = await api.inspectRule({ ruleId: rule.id });
    inspectReportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    emit("notify", t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    inspectingKey.value = "";
  }
}

// ---------------------------------------------------------------------------
// Global keyboard shortcuts & lifecycle
// ---------------------------------------------------------------------------

watch(
  [view, workspaceDirty],
  () => {
    emit("dirtyChange", view.value === "workspace" && workspaceDirty.value, workspaceDirty.value ? 1 : 0);
  },
  { immediate: true },
);

function onKeydown(event: KeyboardEvent) {
  if (view.value !== "workspace") return;
  const mod = event.ctrlKey || event.metaKey;
  if (!mod) return;
  if (event.key.toLowerCase() === "s") {
    event.preventDefault();
    void saveDraft();
  }
}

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
  window.addEventListener("keydown", onKeydown);
});

onBeforeUnmount(() => {
  if (validateTimer) clearTimeout(validateTimer);
  if (dirtyTimer) clearTimeout(dirtyTimer);
  window.removeEventListener("beforeunload", onBeforeUnload);
  window.removeEventListener("keydown", onKeydown);
  emit("dirtyChange", false, 0);
});
</script>

<template>
  <div
    class="st-page st-settings-page st-rule-page"
    :class="{ 'st-rule-page--studio': view === 'workspace' }"
  >
    <template v-if="view === 'library'">
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--blue">
            <FileText class="h-3.5 w-3.5" />
          </span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("规则工作台") }}</h2>
            <p class="st-card-meta">
              {{ t("按策略组可视化管理规则与动态地区策略，内置批量粘贴、常用模板、实时校验与即时路由测试。") }}
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton
            v-if="rulesLoaded && !hasPresetRule"
            type="button"
            variant="quiet"
            size="sm"
            :loading="restoringPreset"
            @click="requestRestorePreset"
          >
            <RotateCcw class="h-3.5 w-3.5" />
            {{ t("找回已删预设（{count}）", { count: 1 }) }}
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
        <div class="sg-lib-toolbar">
          <div class="sg-lib-search-row">
            <div class="sg-lib-search">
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
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              class="sg-lib-refresh"
              :title="t('刷新')"
              :aria-label="t('刷新')"
              :loading="loadingRules"
              @click="loadRules"
            >
              <RefreshCw class="h-3.5 w-3.5" />
              <span class="hidden sm:inline">{{ t("刷新") }}</span>
            </UiButton>
          </div>
          <div class="sg-lib-filters">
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

        <UiPageLoading v-if="loadingRules && !rulesLoaded" :label="t('正在加载规则...')" />
        <div v-else-if="rulesError && !rulesLoaded" class="flex flex-col items-center gap-3 py-12 text-center">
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
            <UiButton type="button" variant="quiet" size="sm" :loading="restoringPreset" @click="requestRestorePreset">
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
                <span v-if="rule.id === PRESET_RULE_ID" class="st-rule-badge st-rule-badge--inline">
                  {{ t("预设") }}
                </span>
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
                <span class="st-rule-chip">{{ t("策略组 {count}", { count: rule.stats.groupCount }) }}</span>
                <span v-if="rule.stats.extraRules" class="st-rule-chip">
                  {{ t("动态追加 {count}", { count: rule.stats.extraRules }) }}
                </span>
              </div>
            </div>
            <div class="st-rule-actions">
              <UiButton type="button" variant="primary" size="sm" @click="openRule(rule, false)">
                <Pencil class="h-3.5 w-3.5" />
                {{ t("编辑") }}
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :loading="inspectingKey === rule.id"
                :disabled="Boolean(inspectingKey) && inspectingKey !== rule.id"
                @click="inspectRule(rule)"
              >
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
                <span>{{ t("复制地址") }}</span>
              </UiButton>
              <UiButton
                v-if="rule.id === PRESET_RULE_ID"
                type="button"
                variant="quiet"
                size="sm"
                :disabled="!rule.presetModified"
                :loading="restoringPreset"
                :title="rule.presetModified ? t('重置预设') : t('当前已是默认预设，无需重置')"
                @click="requestRestorePreset"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                <span>{{ t("重置预设") }}</span>
              </UiButton>
              <UiButton
                type="button"
                variant="danger-quiet"
                size="sm"
                :title="t('删除规则')"
                :aria-label="t('删除规则')"
                @click="requestDeleteRule(rule)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("删除") }}</span>
              </UiButton>
            </div>
          </article>
        </div>
      </section>
    </template>

    <template v-else>
      <DraftSaveBar
        :dirty="workspaceDirty && !readOnlyMode"
        :dirty-count="diffSummary.addedCount + diffSummary.removedCount + diffSummary.modifiedCount || 1"
        :saving="savingDraft"
        :hint="t('保存后立即生效，支持 Ctrl/⌘ + S 快捷保存')"
        :compact-hint="t('保存后立即生效')"
        :save-label="isPublished ? t('保存更改') : t('保存草稿')"
        @save="saveDraft"
        @reset="revertDraft"
      />

      <header class="sg-studio-header">
        <div class="sg-head-main">
          <div class="sg-head-identity">
            <button
              type="button"
              class="sg-back-btn"
              :title="t('返回规则库')"
              :aria-label="t('返回规则库')"
              @click="requestBackToLibrary"
            >
              <ArrowLeft class="h-4 w-4 shrink-0" />
              <span class="sg-back-label">{{ t("规则库") }}</span>
            </button>
            <span class="sg-head-sep" aria-hidden="true" />
            <div class="sg-head-title-wrap">
              <el-input
                v-if="!readOnlyMode"
                v-model="draft.name"
                size="small"
                class="sg-head-name-input"
                :aria-label="t('规则名称')"
                :placeholder="t('规则名称')"
                maxlength="200"
                @blur="scheduleValidate(180)"
              />
              <h2 v-else class="sg-head-title">{{ draft.name }}</h2>
              <div class="sg-head-badges">
                <span class="st-rule-badge" :class="statusBadgeClass(draft.status)">
                  {{ ruleStatusLabel(draft.status) }}
                </span>
                <span v-if="readOnlyMode" class="st-rule-badge st-rule-badge--muted">
                  <Lock class="mr-1 inline h-3 w-3" />
                  {{ t("查看模式") }}
                </span>
                <span v-if="errorCount" class="st-rule-badge st-rule-badge--err">
                  {{ t("{count} 个错误", { count: errorCount }) }}
                </span>
              </div>
            </div>
          </div>

          <div class="sg-head-actions">
            <div class="sg-head-group sg-desktop-only-group">
              <UiButton type="button" variant="quiet" size="sm" @click="dynamicDrawerOpen = true">
                <Sparkles class="h-3.5 w-3.5" />
                <span>{{ t("动态策略") }}</span>
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                @click="diagOpen = !diagOpen"
              >
                <PanelRightClose v-if="diagOpen" class="h-3.5 w-3.5" />
                <PanelRightOpen v-else class="h-3.5 w-3.5" />
                <span>{{ t("诊断面板") }}</span>
              </UiButton>
            </div>

            <span class="sg-head-sep sg-head-sep--actions" aria-hidden="true" />

            <div class="sg-head-group">
              <template v-if="!readOnlyMode">
                <UiButton type="button" variant="quiet" size="sm" :loading="savingDraft" @click="saveDraft">
                  <Save class="h-3.5 w-3.5" />
                  <span>{{ isPublished ? t("保存更改") : t("保存草稿") }}</span>
                </UiButton>
                <UiButton v-if="!isPublished" type="button" variant="primary" size="sm" @click="openPublishDialog">
                  <Send class="h-3.5 w-3.5" />
                  <span>{{ t("发布") }}</span>
                </UiButton>
                <UiButton v-else type="button" variant="primary" size="sm" @click="openPublicDialog">
                  <Globe class="h-3.5 w-3.5" />
                  <span>{{ t("规则配置") }}</span>
                </UiButton>
              </template>
              <UiButton
                v-else
                type="button"
                variant="primary"
                size="sm"
                @click="enterEditMode"
              >
                <Pencil class="h-3.5 w-3.5" />
                <span>{{ t("编辑") }}</span>
              </UiButton>
            </div>

            <div class="sg-head-icons">
              <button
                v-if="!readOnlyMode"
                type="button"
                class="sg-head-icon-btn"
                :disabled="workspaceDirty"
                :title="workspaceDirty ? t('请先保存或放弃更改再切换查看模式') : t('查看模式')"
                :aria-label="t('查看模式')"
                @click="enterReadOnly"
              >
                <Eye class="h-3.5 w-3.5" />
                <span>{{ t("查看") }}</span>
              </button>
              <button
                type="button"
                class="sg-head-icon-btn"
                :disabled="Boolean(inspectingKey)"
                :title="t('规则检验')"
                :aria-label="t('规则检验')"
                @click="inspectCurrent"
              >
                <RefreshCw v-if="inspectingKey === '__current__'" class="h-3.5 w-3.5 animate-spin" />
                <ScanSearch v-else class="h-3.5 w-3.5" />
                <span>{{ t("检验") }}</span>
              </button>
              <button
                v-if="currentRuleId"
                type="button"
                class="sg-head-icon-btn sg-head-icon-btn--danger"
                :title="t('删除规则')"
                :aria-label="t('删除规则')"
                @click="requestDeleteCurrent"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("删除") }}</span>
              </button>
            </div>
          </div>
        </div>

        <div
          v-if="(!readOnlyMode && (errorsName || savingError)) || publicGroups.length || draft.source.label"
          class="sg-head-meta"
        >
          <p v-if="!readOnlyMode && errorsName" class="st-field-error text-xs m-0">{{ errorsName }}</p>
          <p v-if="!readOnlyMode && savingError" class="st-field-error text-xs m-0">{{ savingError }}</p>
          <div v-if="publicGroups.length" class="sg-head-meta-row">
            <div class="sg-head-meta-groups">
              <Globe class="h-3.5 w-3.5 shrink-0" />
              <span v-for="group in publicGroups" :key="group" class="st-rule-chip">{{ group }}</span>
            </div>
            <div class="sg-head-url-wrap">
              <span class="mono sg-head-url" :title="publicUrl">{{ publicUrl }}</span>
              <button type="button" class="sg-head-copy" :title="t('复制规则地址')" :aria-label="t('复制规则地址')" @click="copyCurrentUrl">
                <Copy class="h-3.5 w-3.5" />
                <span>{{ t("复制") }}</span>
              </button>
            </div>
          </div>
          <div v-else-if="draft.source.label" class="sg-head-meta-row">
            <FileText class="h-3.5 w-3.5 shrink-0" />
            <span class="truncate">{{ draft.source.label }}</span>
            <span v-if="draft.source.group" class="st-rule-chip">{{ draft.source.group }}</span>
          </div>
        </div>
      </header>

      <!-- Mobile pane switcher -->
      <div class="sg-mobile-tabs" role="tablist">
        <button type="button" role="tab" :class="{ 'is-active': mobilePane === 'rules' }" @click="mobilePane = 'rules'">
          {{ t("规则") }}
        </button>
        <button type="button" role="tab" :class="{ 'is-active': mobilePane === 'groups' }" @click="mobilePane = 'groups'">
          {{ t("策略组") }}
        </button>
        <button type="button" role="tab" :class="{ 'is-active': mobilePane === 'dynamic' }" @click="mobilePane = 'dynamic'">
          {{ t("动态") }}
        </button>
        <button type="button" role="tab" :class="{ 'is-active': mobilePane === 'diag' }" @click="mobilePane = 'diag'">
          {{ t("诊断") }}
        </button>
      </div>

      <!-- Studio main workspace -->
      <div class="sg-studio-grid" :class="{ 'has-diag': diagOpen }">
        <RuleGroupSidebar
          class="sg-studio-sidebar"
          :class="{ 'is-mobile-visible': mobilePane === 'groups' }"
          :groups="draft.spec.groups"
          :entries="draft.spec.entries"
          :extra-rule-count="draft.profile.extraRules.length"
          :removed-groups="draft.profile.removedGroups"
          :selected-filter="selectedGroupFilter"
          :disabled="readOnlyMode"
          @update:selected-filter="(key) => { selectedGroupFilter = key; mobilePane = 'rules'; }"
          @create-group="onCreateGroup"
          @update-group="onUpdateGroup"
          @move-group="onMoveGroup"
          @request-remove-group="requestRemoveGroup"
        />

        <div class="sg-studio-center" :class="{ 'is-mobile-visible': mobilePane === 'rules' }">
          <RuleEntryTable
            :entries="draft.spec.entries"
            :groups="draft.spec.groups"
            :extra-rules="draft.profile.extraRules"
            :selected-filter="selectedGroupFilter"
            :target-options="targetOptions"
            :issues="issues"
            :highlighted-entry-id="highlightedEntryId"
            :focus-entry-id="pendingFocusEntryId"
            :disabled="readOnlyMode"
            @add-entry="onAddEntry"
            @remove-entry="onRemoveEntry"
            @move-entry="onMoveEntry"
            @update-entry="onUpdateEntry"
            @bulk-insert="onBulkInsert"
            @batch-target="onBatchTarget"
            @batch-enable="onBatchEnable"
            @batch-delete="onBatchDelete"
            @update-extra-rules="onUpdateExtraRules"
            @focus-consumed="pendingFocusEntryId = ''"
            @validate="scheduleValidate(180)"
          />
        </div>

        <div class="sg-studio-dynamic-mobile" :class="{ 'is-mobile-visible': mobilePane === 'dynamic' }">
          <RuleDynamicDrawer
            :model-value="draft.profile"
            :groups="draft.spec.groups"
            :disabled="readOnlyMode"
            @validate="scheduleValidate(180)"
          />
        </div>

        <RuleDiagnosticsPanel
          v-if="diagOpen || mobilePane === 'diag'"
          class="sg-studio-diag"
          :class="{ 'is-mobile-visible': mobilePane === 'diag' }"
          :validation="validation"
          :validating="validating"
          :validation-error="validationError"
          :preview="preview"
          :preview-loading="previewLoading"
          :route-testing="routeTesting"
          :route-test-input="routeTestInput"
          :diff="diffSummary"
          :rule-id="currentRuleId"
          :disabled="readOnlyMode"
          @update:route-test-input="(v) => (routeTestInput = v)"
          @run-route-test="runRouteTest"
          @run-validate="runValidate"
          @refresh-preview="fetchPreview()"
          @locate-issue="locateIssue"
          @locate-rule-value="locateRuleValue"
          @locate-entry-id="locateEntryById"
          @revert-diff-item="revertDiffItem"
          @revert-all-diff="revertAllDiff"
          @copy-ini="copyRenderedIni"
        />
      </div>
    </template>

    <!-- Dynamic policy dialog -->
    <UiDialog
      :open="dynamicDrawerOpen"
      size="lg"
      :title="t('动态能力与地区策略')"
      :description="t('可视化配置动态地区分组命名、兜底组、隐藏策略组、选择器分配与测速模板。')"
      @update:open="(val) => { if (!val) { dynamicDrawerOpen = false; scheduleValidate(180); } }"
    >
      <RuleDynamicDrawer
        :model-value="draft.profile"
        :groups="draft.spec.groups"
        :disabled="readOnlyMode"
        @validate="scheduleValidate(180)"
      />
      <template #footer>
        <UiButton type="button" variant="primary" size="sm" @click="dynamicDrawerOpen = false">
          {{ t("完成") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Source picker dialog -->
    <UiDialog
      :open="sourceDialogOpen"
      size="lg"
      :title="t('新建规则：选择来源')"
      :description="t('从规则配置中选择规则来源，或填写外部规则地址，解析为结构化草稿；发布前不会影响规则配置')"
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
          <UiButton type="button" variant="quiet" size="sm" @click="loadSources">{{ t("重新加载") }}</UiButton>
        </div>
        <p v-else-if="!filteredSources.length" class="py-8 text-center text-sm text-ink-3">
          {{ t("没有匹配的来源规则") }}
        </p>
        <div v-else class="space-y-2 max-h-64 overflow-y-auto">
          <button
            v-for="source in filteredSources"
            :key="sourceKey(source)"
            type="button"
            class="sg-source-opt"
            :disabled="Boolean(parsingKey)"
            @click="startFromSource(source)"
          >
            <div class="flex min-w-0 flex-1 flex-col gap-0.5 text-left">
              <div class="flex flex-wrap items-center gap-2">
                <strong class="truncate text-sm text-ink">{{ source.label }}</strong>
                <span v-if="source.group" class="st-rule-chip">{{ source.group }}</span>
              </div>
              <span class="truncate text-[11px] text-ink-3 mono">{{ source.url }}</span>
            </div>
            <span class="shrink-0 text-xs text-ink-3">
              {{ parsingKey === sourceKey(source) ? t("正在解析...") : t("解析") }}
            </span>
          </button>
        </div>
        <div class="pt-3 border-t border-line space-y-2">
          <label class="st-label">{{ t("外部规则地址") }}</label>
          <div class="flex flex-col gap-2 sm:flex-row">
            <el-input
              v-model="sourceUrlInput"
              class="mono min-w-0 flex-1"
              :aria-label="t('外部规则地址')"
              placeholder="https://example.com/rules.ini"
              clearable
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
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" :disabled="Boolean(parsingKey)" @click="sourceDialogOpen = false">
          {{ t("取消") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Publish dialog -->
    <UiDialog
      :open="publishDialogOpen"
      size="md"
      :title="t('发布规则')"
      :description="t('确认修改后发布到规则库，并可同时加入公开页规则配置')"
      @update:open="(value) => !value && !publishing && (publishDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publishError" :title="publishError" type="error" :closable="false" show-icon />
        <div>
          <label class="st-label st-label--required">{{ t("规则名称") }}</label>
          <el-input v-model="publishForm.name" :aria-label="t('规则名称')" maxlength="200" />
        </div>
        <div>
          <label class="st-label">{{ t("规则说明") }}</label>
          <el-input v-model="publishForm.description" :aria-label="t('规则说明')" maxlength="240" />
        </div>
        <div class="flex items-start justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-sm font-medium text-ink">{{ t("同时加入规则配置") }}</p>
            <p class="text-xs text-ink-3">{{ t("加入后可在公开页直接选择该规则") }}</p>
          </div>
          <UiSwitch v-model="publishForm.addToPublicConfig" :label="t('同时加入规则配置')" />
        </div>
        <div v-if="publishForm.addToPublicConfig">
          <label class="st-label st-label--required">{{ t("规则配置分组") }}</label>
          <UiSelect v-model="publishForm.group" :options="publicGroupOptions" :aria-label="t('规则配置分组')" />
          <el-input
            v-if="publishForm.group === publicGroupCustomValue"
            v-model="publishForm.customGroup"
            class="mt-2"
            :aria-label="t('自定义分组名称')"
            maxlength="40"
          />
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" :disabled="publishing" @click="publishDialogOpen = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" :loading="publishing" @click="submitPublish">
          <Send class="h-3.5 w-3.5" />
          {{ t("确认发布") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Public config dialog -->
    <UiDialog
      :open="publicDialogOpen"
      size="md"
      :title="t('规则配置分组')"
      :description="t('选择该规则在公开页使用的规则配置分组')"
      @update:open="(value) => !value && !publicSaving && (publicDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publicError" :title="publicError" type="error" :closable="false" show-icon />
        <div class="break-all rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-3">
          <span class="mono">{{ publicUrl }}</span>
        </div>
        <div>
          <label class="st-label">{{ t("规则配置分组") }}</label>
          <UiSelect v-model="publicForm.group" :options="publicGroupOptions" :aria-label="t('规则配置分组')" />
          <el-input
            v-if="publicForm.group === publicGroupCustomValue"
            v-model="publicForm.customGroup"
            class="mt-2"
            :aria-label="t('自定义分组名称')"
            maxlength="40"
          />
        </div>
      </div>
      <template #footer>
        <UiButton v-if="publicGroups.length" type="button" variant="quiet" size="sm" :disabled="publicSaving" @click="removeFromPublicConfig">
          <Trash2 class="h-3.5 w-3.5" />
          {{ t("移出规则配置") }}
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" :disabled="publicSaving" @click="publicDialogOpen = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" :loading="publicSaving" @click="savePublicConfig">
          <Save class="h-3.5 w-3.5" />
          {{ publicGroups.length ? t("更新规则配置") : t("加入规则配置") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Group removal dialog -->
    <UiDialog
      :open="groupRemovalOpen"
      size="md"
      :title="pendingGroupRemoval ? t('删除策略组「{name}」？', { name: pendingGroupRemoval.name }) : t('删除策略组')"
      :description="t('删除后会从规则定义、规则目标与其他策略组成员中清理该组；保存并发布后生效。')"
      @update:open="(value) => !value && closeGroupRemoval()"
    >
      <div v-if="pendingGroupRemoval && groupRemovalPlan" class="space-y-4">
        <div class="rounded-field border border-line bg-soft p-3 text-xs text-ink-2">
          <p>
            {{
              t("引用规则 {entries} 条，其他分组成员引用 {members} 处。", {
                entries: groupRemovalPlan.impact.entriesRetargeted + groupRemovalPlan.impact.entriesRemoved,
                members: groupRemovalPlan.impact.membersRemoved,
              })
            }}
          </p>
        </div>
        <div class="space-y-2" role="radiogroup">
          <button
            v-for="option in groupRemovalOptions"
            :key="option.value"
            type="button"
            class="sg-remove-opt"
            :class="{ 'is-active': groupRemovalStrategy === option.value }"
            role="radio"
            :aria-checked="groupRemovalStrategy === option.value"
            @click="groupRemovalStrategy = option.value"
          >
            <strong class="text-xs text-ink">{{ option.label }}</strong>
            <span class="text-[11px] text-ink-3">{{ option.description }}</span>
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

    <RuleInspectReportDialog
      v-model:open="inspectReportOpen"
      :report="inspectReport"
      variant="admin"
      :show-fork="false"
    />
  </div>
</template>

<style scoped>
.st-rule-card {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  padding: 14px;
  box-shadow: var(--st-shadow-1);
}

.st-rule-card-main {
  min-width: 0;
  flex: 1 1 280px;
}

.st-rule-name {
  font-size: 14px;
  font-weight: 600;
  color: var(--st-ink);
}

.st-rule-desc {
  margin-top: 4px;
  font-size: 12px;
  color: var(--st-ink-2);
}

.st-rule-meta {
  margin-top: 4px;
  font-size: 11px;
  color: var(--st-ink-3);
}

.st-rule-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 8px;
}

.st-rule-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
}

.st-rule-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
}

.st-rule-badge--ok {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-rule-badge--draft,
.st-rule-badge--muted {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}

.st-rule-badge--public {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-rule-badge--err {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-rule-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-mobile-tabs {
  display: none;
  grid-template-columns: repeat(4, 1fr);
  gap: 4px;
  padding: 4px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-mobile-tabs button {
  min-height: 36px;
  border: 0;
  border-radius: var(--st-r-md);
  background: transparent;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.sg-mobile-tabs button.is-active {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-rule-page--studio {
  flex: 1 1 0%;
  min-height: 0;
  overflow: hidden;
}

.sg-studio-header {
  flex: 0 0 auto;
  display: flex;
  flex-direction: column;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-head-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding: 10px 14px;
}

.sg-head-identity {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  flex: 1 1 320px;
}

.sg-back-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex-shrink: 0;
  min-height: 32px;
  padding: 0 9px;
  border: 1px solid transparent;
  border-radius: var(--st-r-md);
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 500;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-back-btn:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-head-sep {
  width: 1px;
  height: 20px;
  flex-shrink: 0;
  background: var(--st-line);
}

.sg-head-title-wrap {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
  flex: 1;
}

.sg-head-name-input {
  flex: 1 1 180px;
  min-width: 140px;
  max-width: 340px;
}

.sg-head-title {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-head-badges {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-head-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sg-head-group {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-head-icons {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-head-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  height: 30px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: all var(--st-t-fast) var(--st-ease);
}

.sg-head-icon-btn:hover:not(:disabled) {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-head-icon-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.sg-head-icon-btn--danger:hover:not(:disabled) {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-head-meta {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 7px 14px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.sg-head-meta-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  min-width: 0;
}

.sg-head-meta-groups {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.sg-head-url-wrap {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  flex: 1 1 200px;
}

.sg-head-url {
  min-width: 0;
  flex: 1 1 auto;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-head-copy {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  flex-shrink: 0;
  height: 24px;
  padding: 0 7px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  white-space: nowrap;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-head-copy:hover {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
}

.sg-lib-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sg-lib-search-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex: 1 1 260px;
}

.sg-lib-search {
  min-width: 0;
  flex: 1;
}

.sg-lib-refresh {
  flex-shrink: 0;
}

.sg-lib-filters {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-head-copy:hover {
  background: var(--st-bg-sink);
  color: var(--st-ink);
}

.sg-studio-grid {
  flex: 1 1 0%;
  min-height: 460px;
  display: grid;
  grid-template-columns: 248px minmax(0, 1fr);
  gap: 12px;
  align-items: stretch;
  width: 100%;
  min-width: 0;
}

.sg-studio-grid.has-diag {
  grid-template-columns: 248px minmax(0, 1fr) 316px;
}

.sg-studio-sidebar,
.sg-studio-diag {
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.sg-studio-center {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.sg-studio-dynamic-mobile {
  display: none;
  min-width: 0;
}

.sg-source-opt {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease);
}

.sg-source-opt:hover:not(:disabled) {
  border-color: var(--st-brand-line);
}

.sg-remove-opt {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 100%;
  text-align: left;
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  cursor: pointer;
}

.sg-remove-opt.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}

@media (max-width: 1360px) {
  .sg-studio-grid {
    grid-template-columns: 224px minmax(0, 1fr);
  }

  .sg-studio-grid.has-diag {
    grid-template-columns: 216px minmax(0, 1fr) 276px;
  }
}

@media (max-width: 1159px) {
  .st-rule-page--studio {
    flex: 1 0 auto;
    overflow: visible;
  }

  .sg-studio-grid {
    flex: 1 1 auto;
    min-height: 480px;
  }

  .sg-studio-grid.has-diag {
    grid-template-columns: 220px minmax(0, 1fr);
    grid-template-rows: minmax(460px, calc(100dvh - 220px)) auto;
  }

  .sg-studio-diag {
    grid-column: 1 / -1;
    height: auto;
    max-height: 440px;
  }
}

@media (max-width: 1023px) {
  .st-rule-page--studio {
    flex: none;
    overflow: visible;
  }

  .sg-desktop-only-group,
  .sg-head-sep--actions {
    display: none !important;
  }

  .sg-mobile-tabs {
    display: grid;
  }

  .sg-studio-grid,
  .sg-studio-grid.has-diag {
    flex: none;
    min-height: 0;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto;
  }

  .sg-studio-sidebar,
  .sg-studio-center,
  .sg-studio-dynamic-mobile,
  .sg-studio-diag {
    display: none;
    height: auto;
    max-height: none;
  }

  .sg-studio-sidebar.is-mobile-visible,
  .sg-studio-center.is-mobile-visible,
  .sg-studio-dynamic-mobile.is-mobile-visible,
  .sg-studio-diag.is-mobile-visible {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
}

@media (max-width: 639px) {
  .st-rule-actions {
    width: 100%;
  }

  .sg-lib-search-row {
    width: 100%;
    flex: 1 1 100%;
  }

  .sg-lib-filters {
    width: 100%;
  }

  .sg-lib-filters > * {
    flex: 1 1 0;
  }

  .sg-head-main {
    padding: 10px 12px;
  }

  .sg-head-identity {
    flex: 1 1 100%;
  }

  .sg-head-name-input {
    max-width: none;
  }

  .sg-head-actions {
    width: 100%;
    justify-content: space-between;
  }

  .sg-head-icon-btn {
    height: 34px;
    padding: 0 10px;
  }

  .sg-head-copy {
    height: 28px;
    padding: 0 8px;
  }

  .sg-head-sep {
    display: none;
  }
}
</style>
