<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleEntrySpec, RuleGroupSpec, RuleIssue } from "@shared/types";
import {
  Check,
  ChevronDown,
  ClipboardPaste,
  GripVertical,
  LayoutTemplate,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  Trash2,
  X,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";
import { ruleIssueText } from "../../ruleCenterUi";
import {
  composeExtraRule,
  formatExtraRuleParts,
  isFinalEntry,
  parseBulkRuleText,
  suggestTemplateTarget,
} from "./ruleStudio";
import {
  useRuleTemplates,
  type EditableTemplatePack,
  type TemplateTargetHint,
} from "./useRuleTemplates";
import { moveItemForPreview, useSortableDrag } from "../../composables/useSortableDrag";
import type { GroupFilterKey } from "./RuleGroupSidebar.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";
import UiSelect from "../ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    entries: RuleEntrySpec[];
    groups: RuleGroupSpec[];
    extraRules: string[];
    selectedFilter: GroupFilterKey;
    targetOptions: Array<{ label: string; value: string }>;
    issues: RuleIssue[];
    highlightedEntryId?: string;
    focusEntryId?: string;
    disabled?: boolean;
  }>(),
  {
    highlightedEntryId: "",
    focusEntryId: "",
    disabled: false,
  },
);

const emit = defineEmits<{
  addEntry: [kind: "inline" | "url" | "final", target?: string];
  removeEntry: [index: number];
  moveEntry: [fromIndex: number, toIndex: number];
  updateEntry: [index: number, patch: Partial<RuleEntrySpec>];
  bulkInsert: [entries: RuleEntrySpec[]];
  batchTarget: [ids: string[], target: string];
  batchEnable: [ids: string[], enabled: boolean];
  batchDelete: [ids: string[]];
  updateExtraRules: [rules: string[]];
  focusConsumed: [];
  validate: [];
}>();

const searchQuery = ref("");
const kindFilter = ref<"all" | "inline" | "url" | "extra">("all");
const selectedIds = ref<string[]>([]);
const batchTargetValue = ref("");
const highlightedExtraIndex = ref<number | null>(null);

const isExtraOnlyView = computed(
  () => props.selectedFilter === "__extra__" || kindFilter.value === "extra",
);
const isFinalView = computed(() => props.selectedFilter === "__final__");
const showKindPills = computed(
  () => props.selectedFilter !== "__extra__" && props.selectedFilter !== "__final__",
);
const showTemplateBtn = computed(
  () => !isExtraOnlyView.value && !isFinalView.value && kindFilter.value !== "url",
);
const showBulkBtn = computed(() => !isExtraOnlyView.value && !isFinalView.value);
const showAddInlineBtn = computed(
  () => !isExtraOnlyView.value && !isFinalView.value && kindFilter.value !== "url",
);
const showAddUrlBtn = computed(
  () => !isExtraOnlyView.value && !isFinalView.value && kindFilter.value !== "inline",
);
const hasFinalEntry = computed(() => props.entries.some((entry) => isFinalEntry(entry)));

const bulkOpen = ref(false);
const bulkText = ref("");
const bulkDefaultTarget = ref("DIRECT");

const entryRowRefs = new Map<string, HTMLElement>();
const entryInputRefs = new Map<string, HTMLInputElement>();
const extraInputRefs = new Map<number, HTMLInputElement>();

function setEntryRef(id: string, el: unknown) {
  if (el instanceof HTMLElement) entryRowRefs.set(id, el);
  else entryRowRefs.delete(id);
}

function setEntryInputRef(id: string, el: unknown) {
  if (el instanceof HTMLInputElement) entryInputRefs.set(id, el);
  else entryInputRefs.delete(id);
}

function setExtraInputRef(index: number, el: unknown) {
  if (el instanceof HTMLInputElement) extraInputRefs.set(index, el);
  else extraInputRefs.delete(index);
}

function scrollElementIntoContainerIfNeeded(el: HTMLElement | null) {
  if (!el) return;
  const container = entryScrollRef.value?.element ?? null;
  if (container) {
    const cRect = container.getBoundingClientRect();
    const eRect = el.getBoundingClientRect();
    if (eRect.top >= cRect.top && eRect.bottom <= cRect.bottom) return;
  }
  el.scrollIntoView({ behavior: "smooth", block: "nearest" });
}

watch(
  () => props.highlightedEntryId,
  async (id) => {
    if (!id) return;
    await nextTick();
    requestAnimationFrame(() => {
      scrollElementIntoContainerIfNeeded(entryRowRefs.get(id) ?? null);
    });
  },
);

function prefersFinePointer(): boolean {
  return (
    typeof window !== "undefined" &&
    Boolean(window.matchMedia?.("(hover: hover) and (pointer: fine)").matches)
  );
}

watch(
  () => props.focusEntryId,
  async (id) => {
    if (!id) return;
    await nextTick();
    const container = entryScrollRef.value?.element ?? null;
    if (container && container.scrollTop > 0) {
      container.scrollTo({ top: 0, behavior: "smooth" });
    }
    const input = entryInputRefs.get(id);
    if (input && prefersFinePointer()) {
      input.focus({ preventScroll: true });
    }
    emit("focusConsumed");
  },
);

watch(
  () => props.selectedFilter,
  (next) => {
    // Switching left-sidebar filter to a dedicated view or group resets incompatible kind pills
    if (next === "__extra__" || next === "__final__") {
      kindFilter.value = "all";
    } else if (kindFilter.value === "extra") {
      kindFilter.value = "all";
    }
  },
);

watch(
  () => props.entries.length,
  () => {
    if (!selectedIds.value.length) return;
    const valid = new Set(props.entries.map((e) => e.id));
    selectedIds.value = selectedIds.value.filter((id) => valid.has(id));
  },
);

const selectedIdSet = computed(() => new Set(selectedIds.value));

// ---------------------------------------------------------------------------
// Single shared target group picker popover (eliminates N * M el-option mounts)
// ---------------------------------------------------------------------------

interface TargetPickerState {
  kind: "entry" | "extra";
  index: number;
  currentValue: string;
}

const targetPickerOpen = ref(false);
const targetAnchorEl = ref<HTMLElement | null>(null);
const targetPicker = ref<TargetPickerState | null>(null);

function closeTargetPicker() {
  targetPickerOpen.value = false;
  targetPicker.value = null;
}

function openTargetPicker(
  kind: "entry" | "extra",
  index: number,
  currentValue: string,
  event: MouseEvent,
) {
  if (props.disabled) return;
  const trigger = event.currentTarget as HTMLElement | null;
  if (
    targetPickerOpen.value &&
    targetPicker.value?.kind === kind &&
    targetPicker.value.index === index
  ) {
    closeTargetPicker();
    return;
  }
  targetAnchorEl.value = trigger;
  targetPicker.value = { kind, index, currentValue };
  targetPickerOpen.value = true;
}

function pickTargetOption(value: string) {
  const ctx = targetPicker.value;
  if (!ctx) return;
  if (ctx.kind === "entry") {
    emit("updateEntry", ctx.index, { target: value });
  } else {
    updateExtraRuleField(ctx.index, "target", value);
    emit("validate");
  }
  closeTargetPicker();
}

function onWindowPointerDownForPicker(event: PointerEvent) {
  if (!targetPickerOpen.value) return;
  const target = event.target as HTMLElement | null;
  if (!target) return;
  if (targetAnchorEl.value?.contains(target)) return;
  if (target.closest(".sg-target-popper")) return;
  closeTargetPicker();
}

function onWindowKeydownForPicker(event: KeyboardEvent) {
  if (event.key === "Escape" && targetPickerOpen.value) {
    closeTargetPicker();
  }
}

watch(targetPickerOpen, (open) => {
  if (open) {
    window.addEventListener("pointerdown", onWindowPointerDownForPicker, true);
    window.addEventListener("keydown", onWindowKeydownForPicker);
  } else {
    window.removeEventListener("pointerdown", onWindowPointerDownForPicker, true);
    window.removeEventListener("keydown", onWindowKeydownForPicker);
  }
});

watch([kindFilter, () => props.selectedFilter], () => {
  if (targetPickerOpen.value) closeTargetPicker();
});

onBeforeUnmount(() => {
  window.removeEventListener("pointerdown", onWindowPointerDownForPicker, true);
  window.removeEventListener("keydown", onWindowKeydownForPicker);
});

function resetInputScroll(event: FocusEvent) {
  const el = event.target as HTMLInputElement | null;
  if (el) el.scrollLeft = 0;
}

function shouldSkipBlurValidate(event: FocusEvent): boolean {
  const input = event.target as HTMLInputElement | null;
  const related = event.relatedTarget as HTMLElement | null;
  if (related?.closest(".sg-rule-del-btn")) return true;
  if (related?.closest(".sg-target-trigger") && !input?.value.trim()) return true;
  return false;
}

function onRuleInputBlur(event: FocusEvent) {
  resetInputScroll(event);
  if (shouldSkipBlurValidate(event)) return;
  emit("validate");
}

function onExtraInputBlur(event: FocusEvent) {
  resetInputScroll(event);
  if (shouldSkipBlurValidate(event)) return;
  emit("validate");
}

const issuesByEntryId = computed(() => {
  const map = new Map<string, RuleIssue[]>();
  for (const issue of props.issues) {
    if (!issue.entryId) continue;
    const list = map.get(issue.entryId) ?? [];
    list.push(issue);
    map.set(issue.entryId, list);
  }
  return map;
});

function firstIssue(entryId: string): RuleIssue | null {
  return issuesByEntryId.value.get(entryId)?.[0] ?? null;
}

const parsedExtraRules = computed(() =>
  props.extraRules.map((rule, index) => {
    const parts = formatExtraRuleParts(rule);
    return { rule, index, value: parts.value, target: parts.target };
  }),
);

const showExtraSection = computed(() => {
  if (kindFilter.value === "inline" || kindFilter.value === "url") return false;
  if (props.selectedFilter === "__final__") return false;
  if (props.selectedFilter === "__all__" || props.selectedFilter === "__extra__") return true;
  return parsedExtraRules.value.some((item) => item.target === props.selectedFilter);
});

const filteredExtraRules = computed(() => {
  if (!showExtraSection.value) return [];
  const q = searchQuery.value.trim().toLowerCase();
  return parsedExtraRules.value.filter((item) => {
    if (
      props.selectedFilter !== "__all__" &&
      props.selectedFilter !== "__extra__" &&
      item.target !== props.selectedFilter
    ) {
      return false;
    }
    if (!q) return true;
    return item.rule.toLowerCase().includes(q);
  });
});

const filteredEntries = computed(() => {
  if (props.selectedFilter === "__extra__" || kindFilter.value === "extra") return [];
  const q = searchQuery.value.trim().toLowerCase();
  const out: Array<{ entry: RuleEntrySpec; index: number }> = [];
  for (let index = 0; index < props.entries.length; index += 1) {
    const entry = props.entries[index]!;
    if (props.selectedFilter === "__final__" && !isFinalEntry(entry)) continue;
    if (
      props.selectedFilter !== "__all__" &&
      props.selectedFilter !== "__final__" &&
      entry.target.trim() !== props.selectedFilter
    ) {
      continue;
    }
    if (kindFilter.value === "inline" && entry.kind === "url") continue;
    if (kindFilter.value === "url" && entry.kind !== "url") continue;
    if (q) {
      const matchVal = entry.value.toLowerCase().includes(q);
      const matchTarget = entry.target.toLowerCase().includes(q);
      if (!matchVal && !matchTarget) continue;
    }
    out.push({ entry, index });
  }
  return out;
});

const canDrag = computed(() => !props.disabled);

const allVisibleSelected = computed(() => {
  const list = filteredEntries.value;
  if (!list.length) return false;
  const set = selectedIdSet.value;
  return list.every(({ entry }) => set.has(entry.id));
});

function toggleSelectAll() {
  if (allVisibleSelected.value) {
    const visible = new Set(filteredEntries.value.map((r) => r.entry.id));
    selectedIds.value = selectedIds.value.filter((id) => !visible.has(id));
  } else {
    const next = new Set(selectedIds.value);
    for (const { entry } of filteredEntries.value) next.add(entry.id);
    selectedIds.value = [...next];
  }
}

function toggleSelectOne(id: string) {
  const idx = selectedIds.value.indexOf(id);
  if (idx >= 0) selectedIds.value.splice(idx, 1);
  else selectedIds.value.push(id);
}

function applyBatchTarget() {
  if (!batchTargetValue.value || !selectedIds.value.length) return;
  emit("batchTarget", [...selectedIds.value], batchTargetValue.value);
}

function applyBatchEnable(enabled: boolean) {
  if (!selectedIds.value.length) return;
  emit("batchEnable", [...selectedIds.value], enabled);
}

function applyBatchDelete() {
  if (!selectedIds.value.length) return;
  emit("batchDelete", [...selectedIds.value]);
  selectedIds.value = [];
}

function defaultAddTarget(): string {
  if (
    props.selectedFilter !== "__all__" &&
    props.selectedFilter !== "__extra__" &&
    props.selectedFilter !== "__final__"
  ) {
    return props.selectedFilter;
  }
  return props.groups[0]?.name.trim() || "DIRECT";
}

// ---------------------------------------------------------------------------
// Drag reorder (unified Pointer Events: works in ALL tabs & filters)
// ---------------------------------------------------------------------------

const entryScrollRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const extraRowRefs = new Map<number, HTMLElement>();

function setExtraRef(origIndex: number, el: unknown) {
  if (el instanceof HTMLElement) extraRowRefs.set(origIndex, el);
  else extraRowRefs.delete(origIndex);
}

const entryDrag = useSortableDrag({
  getContainer: () => entryScrollRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const item = filteredEntries.value[visIdx];
    return item ? entryRowRefs.get(item.entry.id) ?? null : null;
  },
  getItemCount: () => filteredEntries.value.length,
  onCommit: (fromVis, toVis) => {
    const fromItem = filteredEntries.value[fromVis];
    const toItem = filteredEntries.value[toVis];
    if (!fromItem || !toItem || fromItem.index === toItem.index) return;
    emit("moveEntry", fromItem.index, toItem.index);
  },
  edgePx: 76,
  maxSpeedPx: 22,
});

const displayedEntries = computed(() => {
  const indexed = filteredEntries.value.map((item, visIdx) => ({ ...item, visIdx }));
  return canDrag.value
    ? moveItemForPreview(indexed, entryDrag.dragFrom.value, entryDrag.dragTo.value)
    : indexed;
});

function onEntryHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDrag.value) return;
  entryDrag.startDrag(visIdx, event);
}

const extraDrag = useSortableDrag({
  getContainer: () => entryScrollRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const item = filteredExtraRules.value[visIdx];
    return item ? extraRowRefs.get(item.index) ?? null : null;
  },
  getItemCount: () => filteredExtraRules.value.length,
  onCommit: (fromVis, toVis) => {
    const fromItem = filteredExtraRules.value[fromVis];
    const toItem = filteredExtraRules.value[toVis];
    if (!fromItem || !toItem || fromItem.index === toItem.index) return;
    const next = [...props.extraRules];
    const [moved] = next.splice(fromItem.index, 1);
    if (moved !== undefined) next.splice(toItem.index, 0, moved);
    emit("updateExtraRules", next);
    emit("validate");
  },
  edgePx: 76,
  maxSpeedPx: 22,
});

const displayedExtraRules = computed(() => {
  const indexed = filteredExtraRules.value.map((item, visIdx) => ({ ...item, visIdx }));
  return canDrag.value
    ? moveItemForPreview(indexed, extraDrag.dragFrom.value, extraDrag.dragTo.value)
    : indexed;
});

function onExtraHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDrag.value) return;
  extraDrag.startDrag(visIdx, event);
}

// ---------------------------------------------------------------------------
// Dynamic extra rules inline edit
// ---------------------------------------------------------------------------

function handleAddStatic(kind: "inline" | "url" | "final") {
  if (searchQuery.value.trim()) searchQuery.value = "";
  emit("addEntry", kind, defaultAddTarget());
}

function addExtraRule() {
  if (searchQuery.value.trim()) searchQuery.value = "";
  const target = defaultAddTarget();
  const next = [`DOMAIN-SUFFIX,example.com,${target}`, ...props.extraRules];
  emit("updateExtraRules", next);
  highlightedExtraIndex.value = 0;
  setTimeout(() => {
    if (highlightedExtraIndex.value === 0) highlightedExtraIndex.value = null;
  }, 2200);
  void nextTick(() => {
    const container = entryScrollRef.value?.element ?? null;
    if (container && container.scrollTop > 0) {
      container.scrollTo({ top: 0, behavior: "smooth" });
    }
    const input = extraInputRefs.get(0);
    if (input && prefersFinePointer()) {
      input.focus({ preventScroll: true });
      input.select();
    }
  });
}

function updateExtraRuleField(index: number, field: "value" | "target", val: string) {
  const current = props.extraRules[index];
  if (current === undefined) return;
  const parts = formatExtraRuleParts(current);
  const nextRule = composeExtraRule(
    field === "value" ? val : parts.value,
    field === "target" ? val : parts.target || "DIRECT",
  );
  const next = [...props.extraRules];
  next[index] = nextRule;
  emit("updateExtraRules", next);
}

function removeExtraRule(index: number) {
  const next = [...props.extraRules];
  next.splice(index, 1);
  emit("updateExtraRules", next);
  emit("validate");
}

// ---------------------------------------------------------------------------
// Bulk paste dialog
// ---------------------------------------------------------------------------

const bulkPreview = computed(() => {
  if (!bulkOpen.value || !bulkText.value.trim()) {
    return { entries: [], skipped: 0 };
  }
  return parseBulkRuleText(bulkText.value, bulkDefaultTarget.value, props.entries);
});

function openBulkDialog() {
  bulkDefaultTarget.value = defaultAddTarget();
  bulkText.value = "";
  bulkOpen.value = true;
}

function confirmBulkInsert() {
  if (!bulkPreview.value.entries.length) return;
  emit("bulkInsert", bulkPreview.value.entries);
  bulkOpen.value = false;
  bulkText.value = "";
}

// ---------------------------------------------------------------------------
// Template packs CRUD + deleted preset recovery
// ---------------------------------------------------------------------------

const {
  packs: templatePacks,
  deletedPresets,
  createPack,
  updatePack,
  deletePack,
  restorePreset,
  restoreAllPresets,
} = useRuleTemplates();

const templateOpen = ref(false);
const showRecoverPanel = ref(false);
const templateTargetMap = ref<Record<string, string>>({});

const templateEditorOpen = ref(false);
const editingPackId = ref<string | null>(null);
const templateFormError = ref("");
const templateForm = reactive({
  label: "",
  description: "",
  defaultTargetHint: "proxy" as TemplateTargetHint,
  rulesText: "",
});

const targetHintOptions = computed(() => [
  { value: "proxy", label: t("代理分组") },
  { value: "direct", label: t("直连（DIRECT）") },
  { value: "reject", label: t("拦截（REJECT）") },
]);

function syncTemplateTargets() {
  const next: Record<string, string> = { ...templateTargetMap.value };
  for (const pack of templatePacks.value) {
    if (!next[pack.id]) {
      next[pack.id] = suggestTemplateTarget(pack.defaultTargetHint, props.groups);
    }
  }
  templateTargetMap.value = next;
}

function openTemplateDialog() {
  syncTemplateTargets();
  showRecoverPanel.value = false;
  templateOpen.value = true;
}

function insertPack(pack: EditableTemplatePack) {
  const target =
    templateTargetMap.value[pack.id] ||
    suggestTemplateTarget(pack.defaultTargetHint, props.groups);
  const parsed = parseBulkRuleText(pack.rules.join("\n"), target, props.entries);
  if (parsed.entries.length) emit("bulkInsert", parsed.entries);
  templateOpen.value = false;
}

function openCreateTemplate() {
  editingPackId.value = null;
  templateFormError.value = "";
  templateForm.label = "";
  templateForm.description = "";
  templateForm.defaultTargetHint = "proxy";
  templateForm.rulesText = "";
  templateEditorOpen.value = true;
}

function openEditTemplate(pack: EditableTemplatePack) {
  editingPackId.value = pack.id;
  templateFormError.value = "";
  templateForm.label = pack.label;
  templateForm.description = pack.description;
  templateForm.defaultTargetHint = pack.defaultTargetHint;
  templateForm.rulesText = pack.rules.join("\n");
  templateEditorOpen.value = true;
}

function saveTemplatePack() {
  const label = templateForm.label.trim();
  const rules = templateForm.rulesText
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  if (!label) {
    templateFormError.value = t("请填写模板名称");
    return;
  }
  if (!rules.length) {
    templateFormError.value = t("请至少填写一条规则");
    return;
  }
  const payload = {
    label,
    description: templateForm.description.trim(),
    defaultTargetHint: templateForm.defaultTargetHint,
    rules,
  };
  if (editingPackId.value) {
    updatePack(editingPackId.value, payload);
  } else {
    createPack(payload);
  }
  syncTemplateTargets();
  templateEditorOpen.value = false;
}

function handleDeletePack(pack: EditableTemplatePack) {
  deletePack(pack.id);
}

function handleRestorePreset(id: string) {
  restorePreset(id);
  syncTemplateTargets();
}

function handleRestoreAllPresets() {
  restoreAllPresets();
  syncTemplateTargets();
  showRecoverPanel.value = false;
}
</script>

<template>
  <section class="sg-entry-panel">
    <div class="sg-entry-toolbar">
      <div class="sg-entry-search">
        <el-input
          v-model="searchQuery"
          size="small"
          clearable
          :aria-label="t('搜索规则内容或目标')"
          :placeholder="t('搜索域名、规则集或策略组')"
        >
          <template #prefix>
            <Search class="h-3.5 w-3.5" />
          </template>
        </el-input>
      </div>

      <div v-if="!disabled" class="sg-entry-actions">
        <UiButton v-if="showTemplateBtn" type="button" variant="quiet" size="sm" @click="openTemplateDialog">
          <LayoutTemplate class="h-3.5 w-3.5" />
          <span>{{ t("常用模板") }}</span>
        </UiButton>
        <UiButton v-if="showBulkBtn" type="button" variant="quiet" size="sm" @click="openBulkDialog">
          <ClipboardPaste class="h-3.5 w-3.5" />
          <span>{{ t("批量粘贴") }}</span>
        </UiButton>
        <UiButton
          v-if="isExtraOnlyView"
          type="button"
          variant="primary"
          size="sm"
          @click="addExtraRule"
        >
          <Plus class="h-3.5 w-3.5" />
          <span>{{ t("追加动态规则") }}</span>
        </UiButton>
        <UiButton
          v-else-if="isFinalView && !hasFinalEntry"
          type="button"
          variant="primary"
          size="sm"
          @click="handleAddStatic('final')"
        >
          <Plus class="h-3.5 w-3.5" />
          <span>{{ t("添加兜底规则") }}</span>
        </UiButton>
        <template v-else-if="!isFinalView">
          <UiButton
            v-if="showAddUrlBtn"
            type="button"
            :variant="kindFilter === 'url' ? 'primary' : 'quiet'"
            size="sm"
            @click="handleAddStatic('url')"
          >
            <Plus class="h-3.5 w-3.5" />
            <span>{{ t("添加规则集") }}</span>
          </UiButton>
          <UiButton
            v-if="showAddInlineBtn"
            type="button"
            variant="primary"
            size="sm"
            @click="handleAddStatic('inline')"
          >
            <Plus class="h-3.5 w-3.5" />
            <span>{{ kindFilter === "inline" ? t("添加内联规则") : t("添加规则") }}</span>
          </UiButton>
        </template>
      </div>
    </div>

    <div class="sg-entry-subbar">
      <div v-if="showKindPills" class="sg-entry-kinds" role="group" :aria-label="t('规则类型筛选')">
        <button
          type="button"
          class="sg-kind-pill"
          :class="{ 'is-active': kindFilter === 'all' }"
          @click="kindFilter = 'all'"
        >
          {{ t("全部") }}
        </button>
        <button
          type="button"
          class="sg-kind-pill"
          :class="{ 'is-active': kindFilter === 'inline' }"
          @click="kindFilter = 'inline'"
        >
          {{ t("内联") }}
        </button>
        <button
          type="button"
          class="sg-kind-pill"
          :class="{ 'is-active': kindFilter === 'url' }"
          @click="kindFilter = 'url'"
        >
          {{ t("规则集") }}
        </button>
        <button
          type="button"
          class="sg-kind-pill"
          :class="{ 'is-active': kindFilter === 'extra' }"
          @click="kindFilter = 'extra'"
        >
          {{ t("动态") }}
        </button>
      </div>
      <span v-else class="sg-subbar-view-label">
        {{ selectedFilter === "__extra__" ? t("动态追加规则") : t("兜底规则") }}
      </span>

      <div v-if="!disabled" class="sg-subbar-meta">
        <label v-if="filteredEntries.length" class="sg-select-all">
          <input type="checkbox" :checked="allVisibleSelected" @change="toggleSelectAll" />
          <span>{{ t("全选当前列表") }} ({{ filteredEntries.length }})</span>
        </label>
        <span class="sg-drag-hint">
          {{ t("按住左上角拖拽点排序") }}
        </span>
      </div>
    </div>

    <div v-if="!disabled && selectedIds.length" class="sg-batch-bar">
      <span class="sg-batch-count">
        {{ t("已选 {count} 条", { count: selectedIds.length }) }}
      </span>
      <div class="sg-batch-actions">
        <UiSelect
          v-model="batchTargetValue"
          :options="targetOptions"
          class="sg-batch-select"
          :aria-label="t('批量修改目标分组')"
        />
        <UiButton type="button" variant="quiet" size="sm" :disabled="!batchTargetValue" @click="applyBatchTarget">
          {{ t("改目标") }}
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="applyBatchEnable(true)">
          {{ t("启用") }}
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="applyBatchEnable(false)">
          {{ t("停用") }}
        </UiButton>
        <UiButton type="button" variant="danger" size="sm" @click="applyBatchDelete">
          <Trash2 class="h-3.5 w-3.5" />
          {{ t("删除") }}
        </UiButton>
        <button type="button" class="sg-clear-btn" :aria-label="t('取消选择')" @click="selectedIds = []">
          <X class="h-3.5 w-3.5" />
          <span>{{ t("取消选择") }}</span>
        </button>
      </div>
    </div>

    <UiScrollArea ref="entryScrollRef" class="sg-entry-scroll">

      <div
        v-if="!filteredEntries.length && (!showExtraSection || !filteredExtraRules.length)"
        class="sg-entry-empty"
      >
        <p class="text-sm text-ink-3">{{ t("当前筛选下没有规则") }}</p>
        <div v-if="!disabled" class="mt-3 flex flex-wrap justify-center gap-2">
          <UiButton v-if="isExtraOnlyView" type="button" variant="primary" size="sm" @click="addExtraRule">
            <Plus class="h-3.5 w-3.5" />
            {{ t("追加动态规则") }}
          </UiButton>
          <UiButton v-else-if="isFinalView && !hasFinalEntry" type="button" variant="primary" size="sm" @click="handleAddStatic('final')">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加兜底规则") }}
          </UiButton>
          <template v-else-if="!isFinalView">
            <UiButton v-if="showAddInlineBtn" type="button" variant="primary" size="sm" @click="handleAddStatic('inline')">
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加内联规则") }}
            </UiButton>
            <UiButton v-if="showAddUrlBtn" type="button" :variant="kindFilter === 'url' ? 'primary' : 'quiet'" size="sm" @click="handleAddStatic('url')">
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加规则集") }}
            </UiButton>
            <UiButton v-if="showTemplateBtn" type="button" variant="quiet" size="sm" @click="openTemplateDialog">
              <LayoutTemplate class="h-3.5 w-3.5" />
              {{ t("常用模板") }}
            </UiButton>
          </template>
        </div>
      </div>

      <div v-if="showExtraSection && filteredExtraRules.length" class="sg-extra-section">
        <div class="sg-section-label">
          <span>{{ t("动态追加规则") }} ({{ filteredExtraRules.length }})</span>
          <UiButton v-if="!disabled && !isExtraOnlyView" type="button" variant="quiet" size="sm" @click="addExtraRule">
            <Plus class="h-3 w-3" />
            {{ t("追加动态规则") }}
          </UiButton>
        </div>
        <article
          v-for="item in displayedExtraRules"
          :key="'extra-' + item.index"
          :ref="(el) => setExtraRef(item.index, el)"
          class="sg-rule-card sg-rule-card--extra"
          :class="{
            'is-drag-ghost': extraDrag.dragFrom.value === item.visIdx,
            'is-highlight': highlightedExtraIndex === item.index,
          }"
        >
          <div class="sg-rule-card-top">
            <span
              v-if="canDrag"
              class="sg-drag-handle"
              :title="t('拖拽调整顺序')"
              :aria-label="t('拖拽调整顺序')"
              @pointerdown="onExtraHandlePointerDown(item.visIdx, $event)"
            >
              <GripVertical class="h-4 w-4" />
            </span>
            <span class="sg-badge sg-badge--dynamic">{{ t("动态") }}</span>
            <input
              :ref="(el) => setExtraInputRef(item.index, el)"
              type="text"
              :value="item.value"
              :disabled="disabled"
              class="mono sg-inline-input sg-rule-input"
              :aria-label="t('动态追加规则内容')"
              placeholder="DOMAIN-SUFFIX,example.com"
              @input="updateExtraRuleField(item.index, 'value', ($event.target as HTMLInputElement).value)"
              @keydown.enter="($event.target as HTMLInputElement).blur()"
              @blur="onExtraInputBlur"
            />
          </div>
          <div class="sg-rule-card-foot">
            <div class="sg-rule-target-wrap">
              <span class="sg-foot-label">{{ t("目标") }}</span>
              <button
                type="button"
                class="sg-target-trigger sg-rule-target"
                :class="{ 'is-open': targetPickerOpen && targetPicker?.kind === 'extra' && targetPicker.index === item.index }"
                :disabled="disabled"
                :aria-label="t('目标分组')"
                :aria-expanded="targetPickerOpen && targetPicker?.kind === 'extra' && targetPicker.index === item.index"
                @click="openTargetPicker('extra', item.index, item.target, $event)"
              >
                <span class="sg-target-trigger-label">{{ item.target || "DIRECT" }}</span>
                <ChevronDown class="h-3.5 w-3.5 shrink-0 sg-target-caret" aria-hidden="true" />
              </button>
            </div>
            <button
              v-if="!disabled"
              type="button"
              class="sg-rule-del-btn"
              @click="removeExtraRule(item.index)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("删除") }}</span>
            </button>
          </div>
        </article>
      </div>

      <div v-if="displayedEntries.length" class="sg-entries-list">
        <article
          v-for="{ entry, index, visIdx } in displayedEntries"
          :key="entry.id"
          :ref="(el) => setEntryRef(entry.id, el)"
          class="sg-rule-card"
          :class="{
            'is-disabled': !entry.enabled,
            'is-invalid': Boolean(firstIssue(entry.id)),
            'is-highlight': highlightedEntryId === entry.id,
            'is-drag-ghost': entryDrag.dragFrom.value === visIdx,
          }"
        >
          <div class="sg-rule-card-top">
            <span
              v-if="canDrag"
              class="sg-drag-handle"
              :title="t('拖拽调整顺序')"
              :aria-label="t('拖拽调整顺序')"
              @pointerdown="onEntryHandlePointerDown(visIdx, $event)"
            >
              <GripVertical class="h-4 w-4" />
            </span>
            <input
              v-if="!disabled"
              type="checkbox"
              class="sg-row-check"
              :checked="selectedIdSet.has(entry.id)"
              :aria-label="t('选择第 {index} 条规则', { index: index + 1 })"
              @change="toggleSelectOne(entry.id)"
            />
            <span class="sg-entry-index">{{ index + 1 }}</span>
            <span
              class="sg-badge"
              :class="entry.kind === 'url' ? 'sg-badge--url' : 'sg-badge--inline'"
            >
              {{ entry.kind === "url" ? t("规则集") : t("内联") }}
            </span>
            <input
              :ref="(el) => setEntryInputRef(entry.id, el)"
              type="text"
              :value="entry.value"
              :disabled="disabled"
              class="mono sg-inline-input sg-rule-input"
              :aria-label="entry.kind === 'url' ? t('规则集地址') : t('规则匹配内容')"
              :placeholder="entry.kind === 'url' ? 'https://example.com/rules.list' : 'DOMAIN-SUFFIX,example.com'"
              @input="emit('updateEntry', index, { value: ($event.target as HTMLInputElement).value })"
              @keydown.enter="($event.target as HTMLInputElement).blur()"
              @blur="onRuleInputBlur"
            />
          </div>

          <p v-if="firstIssue(entry.id)" class="sg-entry-issue">
            {{ ruleIssueText(firstIssue(entry.id)!) }}
          </p>

          <div class="sg-rule-card-foot">
            <div class="sg-rule-target-wrap">
              <span class="sg-foot-label">{{ t("目标") }}</span>
              <button
                type="button"
                class="sg-target-trigger sg-rule-target"
                :class="{ 'is-open': targetPickerOpen && targetPicker?.kind === 'entry' && targetPicker.index === index }"
                :disabled="disabled"
                :aria-label="t('目标分组')"
                :aria-expanded="targetPickerOpen && targetPicker?.kind === 'entry' && targetPicker.index === index"
                @click="openTargetPicker('entry', index, entry.target, $event)"
              >
                <span class="sg-target-trigger-label">{{ entry.target || "DIRECT" }}</span>
                <ChevronDown class="h-3.5 w-3.5 shrink-0 sg-target-caret" aria-hidden="true" />
              </button>
            </div>

            <div class="sg-rule-foot-actions">
              <button
                type="button"
                role="switch"
                class="sg-switch"
                :class="{ 'is-on': entry.enabled }"
                :disabled="disabled"
                :aria-checked="entry.enabled"
                :aria-label="t('启用该规则')"
                @click="emit('updateEntry', index, { enabled: !entry.enabled })"
              >
                <span class="sg-switch-thumb" aria-hidden="true" />
              </button>
              <button
                v-if="!disabled"
                type="button"
                class="sg-rule-del-btn"
                @click="emit('removeEntry', index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("删除") }}</span>
              </button>
            </div>
          </div>
        </article>
      </div>
    </UiScrollArea>

    <!-- Single shared target-group popover (fast virtual-ref anchored to clicked trigger) -->
    <el-popover
      :visible="targetPickerOpen"
      :virtual-ref="targetAnchorEl ?? undefined"
      virtual-triggering
      placement="bottom-start"
      :offset="POPUP_OFFSET"
      :show-arrow="false"
      :width="228"
      popper-class="sg-target-popper"
    >
      <div class="sg-target-menu" role="listbox">
        <button
          v-for="opt in targetOptions"
          :key="opt.value"
          type="button"
          role="option"
          class="sg-target-opt"
          :class="{ 'is-selected': targetPicker?.currentValue === opt.value }"
          :aria-selected="targetPicker?.currentValue === opt.value"
          @click="pickTargetOption(opt.value)"
        >
          <span class="truncate">{{ opt.label }}</span>
          <Check v-if="targetPicker?.currentValue === opt.value" class="h-3.5 w-3.5 shrink-0" />
        </button>
      </div>
    </el-popover>

    <!-- Bulk paste dialog -->
    <UiDialog
      :open="bulkOpen"
      size="lg"
      :title="t('批量粘贴规则')"
      :description="t('每行一条，支持 Clash 规则、ruleset=分组,地址、纯域名、CIDR 或规则集 URL，自动去重并插入到兜底规则前。')"
      @update:open="(val) => !val && (bulkOpen = false)"
    >
      <div class="space-y-3">
        <div class="flex flex-wrap items-center gap-3">
          <label class="st-label mb-0">{{ t("默认目标分组") }}</label>
          <UiSelect
            v-model="bulkDefaultTarget"
            :options="targetOptions"
            class="w-48"
            :aria-label="t('默认目标分组')"
          />
        </div>
        <el-input
          v-model="bulkText"
          type="textarea"
          :rows="8"
          class="mono"
          :aria-label="t('粘贴规则内容')"
          placeholder="example.com&#10;DOMAIN-SUFFIX,openai.com,PROXY&#10;https://example.com/rules.list&#10;192.168.0.0/16"
        />
        <p class="st-hint">
          {{
            t("将识别 {count} 条新规则（忽略 {skipped} 条重复或无效行）", {
              count: bulkPreview.entries.length,
              skipped: bulkPreview.skipped,
            })
          }}
        </p>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="bulkOpen = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :disabled="!bulkPreview.entries.length"
          @click="confirmBulkInsert"
        >
          {{ t("插入 {count} 条规则", { count: bulkPreview.entries.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Template packs manager dialog (CRUD + preset recovery) -->
    <UiDialog
      :open="templateOpen"
      size="lg"
      :title="t('常用规则模板')"
      :description="t('支持一键插入预设模板，也可以自定义增删改查；删除预设后可随时找回。')"
      @update:open="(val) => !val && (templateOpen = false)"
    >
      <div class="space-y-3">
        <div class="sg-tpl-bar">
          <UiButton type="button" variant="primary" size="sm" @click="openCreateTemplate">
            <Plus class="h-3.5 w-3.5" />
            <span>{{ t("新建模板") }}</span>
          </UiButton>
          <UiButton
            v-if="deletedPresets.length"
            type="button"
            variant="quiet"
            size="sm"
            @click="showRecoverPanel = !showRecoverPanel"
          >
            <RotateCcw class="h-3.5 w-3.5" />
            <span>{{ t("找回已删预设（{count}）", { count: deletedPresets.length }) }}</span>
          </UiButton>
        </div>

        <div v-if="showRecoverPanel && deletedPresets.length" class="sg-recover-box">
          <div class="flex flex-wrap items-center justify-between gap-2 mb-2">
            <span class="text-xs font-semibold text-ink">{{ t("已删除的预设模板") }}</span>
            <UiButton type="button" variant="quiet" size="sm" @click="handleRestoreAllPresets">
              <RotateCcw class="h-3 w-3" />
              {{ t("全部恢复") }}
            </UiButton>
          </div>
          <div class="space-y-1.5">
            <div v-for="dp in deletedPresets" :key="dp.id" class="sg-recover-row">
              <div class="min-w-0 flex-1">
                <p class="text-xs font-medium text-ink truncate">{{ dp.label }}</p>
                <p class="text-[11px] text-ink-3 truncate">{{ dp.description }}</p>
              </div>
              <UiButton type="button" variant="quiet" size="sm" @click="handleRestorePreset(dp.id)">
                <RotateCcw class="h-3 w-3" />
                <span>{{ t("恢复") }}</span>
              </UiButton>
            </div>
          </div>
        </div>

        <div v-if="!templatePacks.length" class="sg-entry-empty">
          <p class="text-sm text-ink-3">{{ t("暂无可用模板，请新建模板或找回已删除的预设。") }}</p>
        </div>

        <div v-else class="space-y-2.5">
          <article v-for="pack in templatePacks" :key="pack.id" class="sg-pack-card">
            <div class="sg-pack-main">
              <div class="flex flex-wrap items-center gap-2">
                <strong class="text-sm text-ink">{{ pack.label }}</strong>
                <span class="sg-badge" :class="pack.isPreset ? 'sg-badge--inline' : 'sg-badge--dynamic'">
                  {{ pack.isPreset ? t("预设") : t("自定义") }}
                </span>
                <span class="sg-badge sg-badge--muted">
                  {{ t("{count} 条规则", { count: pack.rules.length }) }}
                </span>
              </div>
              <p v-if="pack.description" class="mt-1 text-xs text-ink-3">{{ pack.description }}</p>
            </div>

            <div class="sg-pack-foot">
              <div class="sg-pack-insert">
                <UiSelect
                  :model-value="templateTargetMap[pack.id] ?? 'DIRECT'"
                  :options="targetOptions"
                  class="sg-pack-select"
                  :aria-label="t('目标分组')"
                  @update:model-value="(val: string) => (templateTargetMap[pack.id] = val)"
                />
                <UiButton type="button" variant="primary" size="sm" @click="insertPack(pack)">
                  {{ t("插入") }}
                </UiButton>
              </div>
              <div class="sg-pack-ops">
                <button type="button" class="sg-pack-action" @click="openEditTemplate(pack)">
                  <Pencil class="h-3 w-3" />
                  <span>{{ t("编辑") }}</span>
                </button>
                <button
                  v-if="pack.isPreset"
                  type="button"
                  class="sg-pack-action"
                  :disabled="!pack.isModified"
                  :title="pack.isModified ? t('重置预设') : t('当前已是默认预设，无需重置')"
                  @click="handleRestorePreset(pack.id)"
                >
                  <RotateCcw class="h-3 w-3" />
                  <span>{{ t("重置预设") }}</span>
                </button>
                <button
                  type="button"
                  class="sg-pack-action sg-pack-action--danger"
                  @click="handleDeletePack(pack)"
                >
                  <Trash2 class="h-3 w-3" />
                  <span>{{ t("删除") }}</span>
                </button>
              </div>
            </div>
          </article>
        </div>
      </div>

      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="templateOpen = false">
          {{ t("关闭") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Create / edit template dialog -->
    <UiDialog
      :open="templateEditorOpen"
      size="md"
      :title="editingPackId ? t('编辑规则模板') : t('新建规则模板')"
      :description="t('每行一条规则，保存后可在常用模板列表中一键插入。')"
      @update:open="(val) => !val && (templateEditorOpen = false)"
    >
      <div class="space-y-3">
        <p v-if="templateFormError" class="st-field-error" role="alert">{{ templateFormError }}</p>
        <div>
          <label class="st-label st-label--required">{{ t("模板名称") }}</label>
          <el-input v-model="templateForm.label" :aria-label="t('模板名称')" maxlength="40" />
        </div>
        <div>
          <label class="st-label">{{ t("模板说明") }}</label>
          <el-input v-model="templateForm.description" :aria-label="t('模板说明')" maxlength="120" />
        </div>
        <div>
          <label class="st-label">{{ t("默认目标类型") }}</label>
          <UiSelect
            v-model="templateForm.defaultTargetHint"
            :options="targetHintOptions"
            :aria-label="t('默认目标类型')"
          />
        </div>
        <div>
          <label class="st-label st-label--required">{{ t("规则列表") }}</label>
          <el-input
            v-model="templateForm.rulesText"
            type="textarea"
            :rows="7"
            class="mono"
            :aria-label="t('规则列表')"
            placeholder="DOMAIN-SUFFIX,example.com&#10;IP-CIDR,10.0.0.0/8,no-resolve"
          />
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="templateEditorOpen = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="saveTemplatePack">
          {{ t("保存模板") }}
        </UiButton>
      </template>
    </UiDialog>
  </section>
</template>

<style scoped>
.sg-entry-panel {
  display: flex;
  flex-direction: column;
  flex: 1 1 0%;
  min-width: 0;
  min-height: 0;
  height: 100%;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-entry-toolbar {
  flex: 0 0 auto;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 10px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-entry-search {
  flex: 0 1 248px;
  width: 248px;
  min-width: 180px;
  max-width: 100%;
}

.sg-entry-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 6px;
  margin-left: auto;
  min-height: 32px;
}

.sg-entry-subbar {
  flex: 0 0 auto;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 10px;
  min-height: 44px;
  padding: 7px 12px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-entry-kinds {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}

.sg-subbar-view-label {
  display: inline-flex;
  align-items: center;
  min-height: 28px;
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink-2);
}

.sg-subbar-meta {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 12px;
  margin-left: auto;
}

.sg-kind-pill {
  min-height: 28px;
  padding: 0 10px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
  transition: all var(--st-t-fast) var(--st-ease);
}

.sg-kind-pill.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

@media (max-width: 767px) {
  .sg-entry-search {
    flex: 1 1 100%;
    width: 100%;
  }
  .sg-entry-actions {
    width: 100%;
    margin-left: 0;
    justify-content: flex-start;
  }
  .sg-subbar-meta {
    width: 100%;
    margin-left: 0;
    justify-content: space-between;
  }
}

.sg-batch-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--st-brand-line);
  background: var(--st-brand-soft);
}

.sg-batch-count {
  font-size: 12px;
  font-weight: 600;
  color: var(--st-brand-text);
}

.sg-batch-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-batch-select {
  width: 140px;
}

.sg-clear-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  white-space: nowrap;
  cursor: pointer;
}

.sg-entry-scroll {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 10px 12px 12px;
}

.sg-select-all {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--st-ink-2);
  cursor: pointer;
}

.sg-drag-hint {
  font-size: 11px;
  color: var(--st-ink-3);
}

.sg-entry-empty {
  border: 1px dashed var(--st-line-2);
  border-radius: var(--st-r-lg);
  padding: 36px 16px;
  text-align: center;
  background: var(--st-bg-soft);
}

.sg-extra-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 12px;
}

.sg-section-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink-2);
}

.sg-entries-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sg-rule-card {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  content-visibility: auto;
  contain-intrinsic-size: auto 92px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg);
  overflow: hidden;
  transition: border-color var(--st-t-fast) var(--st-ease), box-shadow var(--st-t-fast) var(--st-ease), opacity var(--st-t-fast) var(--st-ease);
}

.sg-rule-card:hover {
  border-color: var(--st-line-2);
}

.sg-rule-card--extra {
  border-color: color-mix(in srgb, var(--st-violet) 28%, var(--st-line));
}

.sg-rule-card.is-disabled {
  opacity: 0.6;
}

.sg-rule-card.is-invalid {
  border-color: var(--st-danger);
}

.sg-rule-card.is-highlight {
  border-color: var(--st-brand);
  box-shadow: 0 0 0 2px var(--st-brand-soft);
}

.sg-rule-card.is-drag-ghost {
  opacity: 0.34;
  border-style: dashed;
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 6%, var(--st-bg));
  filter: saturate(0.65);
}

.sg-rule-card-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
}

.sg-drag-handle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  width: 26px;
  height: 26px;
  margin-left: -4px;
  border-radius: var(--st-r-sm);
  color: var(--st-ink-3);
  cursor: grab;
  touch-action: none;
}

.sg-drag-handle:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-drag-handle:active {
  cursor: grabbing;
}

.sg-row-check {
  width: 15px;
  height: 15px;
  flex-shrink: 0;
  accent-color: var(--st-brand);
}

.sg-entry-index {
  min-width: 22px;
  text-align: center;
  font-size: 11px;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
}

.sg-rule-input {
  flex: 1 1 200px;
  min-width: 0;
}

.sg-inline-input {
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--st-line-2);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink);
  font-size: 12px;
  line-height: 28px;
  outline: none;
  transition: border-color var(--st-t-fast) var(--st-ease), box-shadow var(--st-t-fast) var(--st-ease);
}

.sg-inline-input::placeholder {
  color: var(--st-ink-3);
  text-overflow: ellipsis;
}

.sg-inline-input:hover:not(:disabled) {
  border-color: var(--st-ink-3);
}

.sg-inline-input:focus {
  border-color: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}

.sg-inline-input:disabled {
  background: var(--st-bg-soft);
  border-color: var(--st-line);
  cursor: not-allowed;
}

.sg-target-trigger {
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 32px;
  padding: 0 10px;
  border: 1px solid var(--st-line-2);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink);
  font-size: 12px;
  text-align: left;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), box-shadow var(--st-t-fast) var(--st-ease);
}

.sg-target-trigger:hover:not(:disabled) {
  border-color: var(--st-ink-3);
}

.sg-target-trigger.is-open,
.sg-target-trigger:focus-visible {
  border-color: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
  outline: none;
}

.sg-target-trigger:disabled {
  background: var(--st-bg-soft);
  border-color: var(--st-line);
  cursor: not-allowed;
}

.sg-target-trigger-label {
  min-width: 0;
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-target-caret {
  color: var(--st-ink-3);
  transition: transform var(--st-t-fast) var(--st-ease);
}

.sg-target-trigger.is-open .sg-target-caret {
  transform: rotate(180deg);
}

.sg-switch {
  position: relative;
  display: inline-flex;
  align-items: center;
  width: 34px;
  height: 19px;
  padding: 2px;
  border: 0;
  border-radius: 999px;
  background: var(--st-line-2);
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease);
}

.sg-switch.is-on {
  background: var(--st-brand);
}

.sg-switch:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.sg-switch-thumb {
  width: 15px;
  height: 15px;
  border-radius: 999px;
  background: #ffffff;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.22);
  transition: transform var(--st-t-fast) var(--st-ease);
}

.sg-switch.is-on .sg-switch-thumb {
  transform: translateX(15px);
}

.sg-entry-issue {
  margin: 0;
  padding: 0 12px 8px;
  font-size: 12px;
  color: var(--st-danger);
}

.sg-rule-card-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-rule-target-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex: 1 1 180px;
}

.sg-foot-label {
  font-size: 11.5px;
  color: var(--st-ink-3);
  white-space: nowrap;
}

.sg-rule-target {
  flex: 0 1 220px;
  min-width: 168px;
  max-width: 100%;
}

.sg-rule-foot-actions {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-left: auto;
}

.sg-rule-del-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 30px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
  transition: all var(--st-t-fast) var(--st-ease);
}

.sg-rule-del-btn:hover {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-badge {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
}

.sg-badge--inline {
  background: var(--st-info-soft);
  color: var(--st-info);
}

.sg-badge--url {
  background: var(--st-teal-soft);
  color: var(--st-teal);
}

.sg-badge--dynamic {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}

.sg-badge--muted {
  background: var(--st-bg-sink);
  color: var(--st-ink-3);
}

/* Template manager */
.sg-tpl-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sg-recover-box {
  padding: 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-brand-line);
  background: var(--st-brand-soft);
}

.sg-recover-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-pack-card {
  display: flex;
  flex-direction: column;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  overflow: hidden;
}

.sg-pack-main {
  padding: 12px 14px;
}

.sg-pack-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 10px;
  padding: 9px 14px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-pack-insert {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex: 1 1 220px;
}

.sg-pack-select {
  min-width: 148px;
  flex: 1 1 160px;
  max-width: 240px;
}

.sg-pack-ops {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-pack-action {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 30px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
}

.sg-pack-action:hover:not(:disabled) {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-pack-action:disabled {
  opacity: 0.42;
  cursor: not-allowed;
}

.sg-pack-action--danger:hover {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

@media (max-width: 1023px) {
  .sg-entry-panel {
    flex: none;
    height: auto;
    overflow: visible;
  }

  .sg-entry-scroll {
    flex: none;
    overflow-y: visible;
  }
}

@media (max-width: 639px) {
  .sg-entry-scroll {
    padding: 10px;
  }

  .sg-entry-toolbar {
    padding: 10px;
  }

  .sg-entry-search {
    flex: 1 1 100%;
    min-width: 0;
  }

  .sg-entry-kinds {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    width: 100%;
    gap: 6px;
  }

  .sg-kind-pill {
    justify-content: center;
    padding: 0 6px;
    min-height: 36px;
  }

  .sg-entry-actions {
    width: 100%;
    justify-content: space-between;
  }

  .sg-rule-input {
    flex: 1 1 100%;
    width: 100%;
  }

  .sg-rule-target-wrap {
    flex: 1 1 100%;
  }

  .sg-rule-target {
    flex: 1;
    min-width: 0;
  }

  .sg-rule-foot-actions {
    width: 100%;
    justify-content: space-between;
    margin-left: 0;
  }

  .sg-rule-del-btn,
  .sg-pack-action {
    min-height: 36px;
  }

  .sg-pack-insert {
    flex: 1 1 100%;
    width: 100%;
  }

  .sg-pack-select {
    max-width: none;
  }

  .sg-pack-ops {
    width: 100%;
  }

  .sg-pack-action {
    flex: 1 1 0;
    justify-content: center;
  }

  .sg-batch-select {
    flex: 1;
    width: auto;
  }

  .sg-inline-input,
  .sg-target-trigger {
    min-height: 36px;
    height: 36px;
    font-size: 13.5px;
  }
}
</style>

<style>
.sg-target-popper.el-popper {
  padding: 4px !important;
  border-color: var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.sg-target-menu {
  display: flex;
  flex-direction: column;
  gap: 1px;
  max-height: min(300px, 50dvh);
  overflow-y: auto;
}

.sg-target-opt {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
  min-height: 32px;
  padding: 0 10px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12px;
  text-align: left;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-target-opt:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-target-opt.is-selected {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}
</style>
