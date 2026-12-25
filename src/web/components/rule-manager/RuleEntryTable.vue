<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleEntrySpec, RuleGroupSpec, RuleIssue } from "@shared/types";
import {
  ClipboardPaste,
  GripVertical,
  LayoutTemplate,
  Pencil,
  Plus,
  Redo2,
  RotateCcw,
  Search,
  Trash2,
  Undo2,
  X,
} from "lucide-vue-next";
import { computed, nextTick, reactive, ref, watch } from "vue";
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
import { useDragAutoScroll } from "./useDragAutoScroll";
import { computeInsertSlot, slotToMoveIndex } from "./dragPlaceholder";
import type { GroupFilterKey } from "./RuleGroupSidebar.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiSwitch from "../ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    entries: RuleEntrySpec[];
    groups: RuleGroupSpec[];
    extraRules: string[];
    selectedFilter: GroupFilterKey;
    targetOptions: Array<{ label: string; value: string }>;
    issues: RuleIssue[];
    highlightedEntryId?: string;
    canUndo?: boolean;
    canRedo?: boolean;
    disabled?: boolean;
  }>(),
  {
    highlightedEntryId: "",
    canUndo: false,
    canRedo: false,
    disabled: false,
  },
);

const emit = defineEmits<{
  addEntry: [kind: "inline" | "url", target?: string];
  removeEntry: [index: number];
  moveEntry: [fromIndex: number, toIndex: number];
  updateEntry: [index: number, patch: Partial<RuleEntrySpec>];
  bulkInsert: [entries: RuleEntrySpec[]];
  batchTarget: [ids: string[], target: string];
  batchEnable: [ids: string[], enabled: boolean];
  batchDelete: [ids: string[]];
  updateExtraRules: [rules: string[]];
  undo: [];
  redo: [];
}>();

const searchQuery = ref("");
const kindFilter = ref<"all" | "inline" | "url" | "extra">("all");
const selectedIds = ref<string[]>([]);
const batchTargetValue = ref("");

const bulkOpen = ref(false);
const bulkText = ref("");
const bulkDefaultTarget = ref("DIRECT");

const entryRowRefs = new Map<string, HTMLElement>();
function setEntryRef(id: string, el: unknown) {
  if (el instanceof HTMLElement) entryRowRefs.set(id, el);
  else entryRowRefs.delete(id);
}

watch(
  () => props.highlightedEntryId,
  async (id) => {
    if (!id) return;
    await nextTick();
    const el = entryRowRefs.get(id);
    if (el) el.scrollIntoView({ behavior: "smooth", block: "center" });
  },
);

watch(
  () => props.entries.map((e) => e.id).join(","),
  () => {
    const valid = new Set(props.entries.map((e) => e.id));
    selectedIds.value = selectedIds.value.filter((id) => valid.has(id));
  },
);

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

const showExtraSection = computed(() => {
  if (kindFilter.value === "inline" || kindFilter.value === "url") return false;
  if (props.selectedFilter === "__final__") return false;
  if (props.selectedFilter === "__all__" || props.selectedFilter === "__extra__") return true;
  return props.extraRules.some((r) => formatExtraRuleParts(r).target === props.selectedFilter);
});

const filteredExtraRules = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  return props.extraRules
    .map((rule, index) => {
      const parts = formatExtraRuleParts(rule);
      return { rule, index, value: parts.value, target: parts.target };
    })
    .filter((item) => {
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
  return props.entries
    .map((entry, index) => ({ entry, index }))
    .filter(({ entry }) => {
      if (props.selectedFilter === "__final__" && !isFinalEntry(entry)) return false;
      if (
        props.selectedFilter !== "__all__" &&
        props.selectedFilter !== "__final__" &&
        entry.target.trim() !== props.selectedFilter
      ) {
        return false;
      }
      if (kindFilter.value === "inline" && entry.kind === "url") return false;
      if (kindFilter.value === "url" && entry.kind !== "url") return false;
      if (!q) return true;
      return (
        entry.value.toLowerCase().includes(q) ||
        entry.target.toLowerCase().includes(q)
      );
    });
});

const canDrag = computed(
  () =>
    !props.disabled &&
    !searchQuery.value.trim() &&
    kindFilter.value === "all" &&
    props.selectedFilter === "__all__",
);

const allVisibleSelected = computed(
  () =>
    filteredEntries.value.length > 0 &&
    filteredEntries.value.every(({ entry }) => selectedIds.value.includes(entry.id)),
);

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
// Drag reorder (HTML5 + Pointer for touch devices)
// ---------------------------------------------------------------------------

const entryScrollRef = ref<HTMLElement | null>(null);
const dragIndex = ref<number | null>(null);
const dropInsertSlot = ref<number | null>(null);
const dragGhostHeight = ref(72);

const draggedEntry = computed(() =>
  dragIndex.value !== null ? props.entries[dragIndex.value] ?? null : null,
);

const draggedVisibleIdx = computed(() => {
  if (dragIndex.value === null) return null;
  const pos = filteredEntries.value.findIndex((item) => item.index === dragIndex.value);
  return pos >= 0 ? pos : null;
});

function showPlaceholderAt(slot: number): boolean {
  if (dragIndex.value === null || dropInsertSlot.value !== slot) return false;
  const fromVis = draggedVisibleIdx.value;
  if (fromVis !== null && (slot === fromVis || slot === fromVis + 1)) return false;
  return true;
}

function updateEntryDropByY(clientY: number) {
  if (dragIndex.value === null) return;
  const visible = filteredEntries.value;
  if (!visible.length) return;
  const elements = visible.map(({ entry, index }) => ({
    index,
    el: entryRowRefs.get(entry.id) ?? null,
  }));
  const currentVisibleSlot =
    dropInsertSlot.value !== null && showPlaceholderAt(dropInsertSlot.value)
      ? dropInsertSlot.value
      : null;
  dropInsertSlot.value = computeInsertSlot(
    elements,
    clientY,
    currentVisibleSlot,
    dragGhostHeight.value + 10,
  );
}

const entryAutoScroll = useDragAutoScroll({
  getContainer: () => entryScrollRef.value,
  onScrollTick: (clientY) => updateEntryDropByY(clientY),
  edgePx: 76,
  maxSpeedPx: 22,
});

function captureEntryGhostHeight(index: number) {
  const entry = props.entries[index];
  const el = entry ? entryRowRefs.get(entry.id) : null;
  if (el) {
    dragGhostHeight.value = Math.min(104, Math.max(54, Math.round(el.getBoundingClientRect().height)));
  }
}

function commitEntryDrop() {
  const from = dragIndex.value;
  const slot = dropInsertSlot.value;
  entryAutoScroll.stop();
  dragIndex.value = null;
  dropInsertSlot.value = null;
  if (from === null || slot === null) return;
  const to = slotToMoveIndex(from, slot);
  if (to !== from) emit("moveEntry", from, to);
}

function onDragStart(index: number, event: DragEvent) {
  if (!canDrag.value) return;
  captureEntryGhostHeight(index);
  dragIndex.value = index;
  dropInsertSlot.value = index;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", String(index));
  }
  entryAutoScroll.start(event.clientY, true);
}

function onScrollDragOver(event: DragEvent) {
  if (!canDrag.value || dragIndex.value === null) return;
  event.preventDefault();
  entryAutoScroll.update(event.clientY);
  updateEntryDropByY(event.clientY);
}

function onScrollDrop(event: DragEvent) {
  if (!canDrag.value || dragIndex.value === null) return;
  event.preventDefault();
  commitEntryDrop();
}

function onDragEnd() {
  entryAutoScroll.stop();
  dragIndex.value = null;
  dropInsertSlot.value = null;
}

let activePointerId: number | null = null;
function onHandlePointerDown(index: number, event: PointerEvent) {
  if (!canDrag.value || event.pointerType === "mouse") return;
  event.preventDefault();
  activePointerId = event.pointerId;
  captureEntryGhostHeight(index);
  dragIndex.value = index;
  dropInsertSlot.value = index;
  const target = event.currentTarget as HTMLElement | null;
  target?.setPointerCapture?.(event.pointerId);
  entryAutoScroll.start(event.clientY, false);
}

function onHandlePointerMove(event: PointerEvent) {
  if (activePointerId !== event.pointerId || dragIndex.value === null) return;
  entryAutoScroll.update(event.clientY);
  updateEntryDropByY(event.clientY);
}

function onHandlePointerUp(event: PointerEvent) {
  if (activePointerId !== event.pointerId) return;
  activePointerId = null;
  commitEntryDrop();
}

// ---------------------------------------------------------------------------
// Dynamic extra rules inline edit
// ---------------------------------------------------------------------------

function addExtraRule() {
  const target = defaultAddTarget();
  emit("updateExtraRules", [...props.extraRules, `DOMAIN-SUFFIX,example.com,${target}`]);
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
}

// ---------------------------------------------------------------------------
// Bulk paste dialog
// ---------------------------------------------------------------------------

const bulkPreview = computed(() =>
  parseBulkRuleText(bulkText.value, bulkDefaultTarget.value, props.entries),
);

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

      <div class="sg-entry-kinds" role="group" :aria-label="t('规则类型筛选')">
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

      <div v-if="!disabled" class="sg-entry-actions">
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :disabled="!canUndo"
          :title="t('撤销 (Ctrl+Z)')"
          :aria-label="t('撤销')"
          @click="emit('undo')"
        >
          <Undo2 class="h-3.5 w-3.5" />
        </UiButton>
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :disabled="!canRedo"
          :title="t('重做 (Ctrl+Shift+Z)')"
          :aria-label="t('重做')"
          @click="emit('redo')"
        >
          <Redo2 class="h-3.5 w-3.5" />
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="openTemplateDialog">
          <LayoutTemplate class="h-3.5 w-3.5" />
          <span>{{ t("常用模板") }}</span>
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="openBulkDialog">
          <ClipboardPaste class="h-3.5 w-3.5" />
          <span>{{ t("批量粘贴") }}</span>
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          @click="selectedFilter === '__extra__' ? addExtraRule() : emit('addEntry', 'inline', defaultAddTarget())"
        >
          <Plus class="h-3.5 w-3.5" />
          <span>{{ selectedFilter === "__extra__" ? t("追加规则") : t("添加规则") }}</span>
        </UiButton>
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
        </button>
      </div>
    </div>

    <div
      ref="entryScrollRef"
      class="sg-entry-scroll"
      @dragover="onScrollDragOver"
      @drop="onScrollDrop"
    >
      <div v-if="!disabled && filteredEntries.length" class="sg-entry-head-row">
        <label class="sg-select-all">
          <input type="checkbox" :checked="allVisibleSelected" @change="toggleSelectAll" />
          <span>{{ t("全选当前列表") }} ({{ filteredEntries.length }})</span>
        </label>
        <span class="sg-drag-hint">
          {{ canDrag ? t("按住左上角拖拽点排序") : t("清除筛选后可拖拽排序") }}
        </span>
      </div>

      <div
        v-if="!filteredEntries.length && (!showExtraSection || !filteredExtraRules.length)"
        class="sg-entry-empty"
      >
        <p class="text-sm text-ink-3">{{ t("当前筛选下没有规则") }}</p>
        <div v-if="!disabled" class="mt-3 flex flex-wrap justify-center gap-2">
          <UiButton type="button" variant="primary" size="sm" @click="emit('addEntry', 'inline', defaultAddTarget())">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加规则") }}
          </UiButton>
          <UiButton type="button" variant="quiet" size="sm" @click="emit('addEntry', 'url', defaultAddTarget())">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加规则集") }}
          </UiButton>
          <UiButton type="button" variant="quiet" size="sm" @click="openTemplateDialog">
            <LayoutTemplate class="h-3.5 w-3.5" />
            {{ t("常用模板") }}
          </UiButton>
        </div>
      </div>

      <div v-if="showExtraSection && filteredExtraRules.length" class="sg-extra-section">
        <div class="sg-section-label">
          <span>{{ t("动态追加规则") }} ({{ filteredExtraRules.length }})</span>
          <UiButton v-if="!disabled" type="button" variant="quiet" size="sm" @click="addExtraRule">
            <Plus class="h-3 w-3" />
            {{ t("追加") }}
          </UiButton>
        </div>
        <article
          v-for="item in filteredExtraRules"
          :key="'extra-' + item.index"
          class="sg-rule-card sg-rule-card--extra"
        >
          <div class="sg-rule-card-top">
            <span class="sg-badge sg-badge--dynamic">{{ t("动态") }}</span>
            <el-input
              :model-value="item.value"
              :disabled="disabled"
              size="small"
              class="mono sg-rule-input"
              :aria-label="t('动态追加规则内容')"
              placeholder="DOMAIN-SUFFIX,example.com"
              @update:model-value="updateExtraRuleField(item.index, 'value', $event)"
            />
          </div>
          <div class="sg-rule-card-foot">
            <UiSelect
              :model-value="item.target"
              :options="targetOptions"
              :disabled="disabled"
              class="sg-rule-target"
              :aria-label="t('目标分组')"
              @update:model-value="updateExtraRuleField(item.index, 'target', $event)"
            />
            <UiButton
              v-if="!disabled"
              type="button"
              variant="quiet"
              size="sm"
              class="sg-rule-del-btn"
              @click="removeExtraRule(item.index)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("删除") }}</span>
            </UiButton>
          </div>
        </article>
      </div>

      <div v-if="filteredEntries.length" class="sg-entries-list">
        <template v-for="({ entry, index }, visIdx) in filteredEntries" :key="entry.id">
          <div
            v-if="showPlaceholderAt(visIdx)"
            class="sg-drop-placeholder"
            :style="{ minHeight: dragGhostHeight + 'px' }"
            aria-hidden="true"
          >
            <span class="sg-drop-placeholder-text mono">
              {{ draggedEntry?.value || t("放置于此") }}
            </span>
          </div>
          <article
            :ref="(el) => setEntryRef(entry.id, el)"
            class="sg-rule-card"
            :class="{
              'is-disabled': !entry.enabled,
              'is-invalid': Boolean(firstIssue(entry.id)),
              'is-highlight': highlightedEntryId === entry.id,
              'is-dragging': dragIndex === index,
            }"
            :draggable="canDrag"
            @dragstart="onDragStart(index, $event)"
            @dragend="onDragEnd"
          >
          <div class="sg-rule-card-top">
            <span
              v-if="canDrag"
              class="sg-drag-handle"
              :title="t('拖拽调整顺序')"
              :aria-label="t('拖拽调整顺序')"
              @pointerdown="onHandlePointerDown(index, $event)"
              @pointermove="onHandlePointerMove"
              @pointerup="onHandlePointerUp"
              @pointercancel="onHandlePointerUp"
            >
              <GripVertical class="h-4 w-4" />
            </span>
            <input
              v-if="!disabled"
              type="checkbox"
              class="sg-row-check"
              :checked="selectedIds.includes(entry.id)"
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
            <el-input
              :model-value="entry.value"
              :disabled="disabled"
              size="small"
              class="mono sg-rule-input"
              :aria-label="entry.kind === 'url' ? t('规则集地址') : t('规则匹配内容')"
              :placeholder="entry.kind === 'url' ? 'https://example.com/rules.list' : 'DOMAIN-SUFFIX,example.com'"
              @update:model-value="emit('updateEntry', index, { value: $event })"
            />
          </div>

          <p v-if="firstIssue(entry.id)" class="sg-entry-issue">
            {{ ruleIssueText(firstIssue(entry.id)!) }}
          </p>

          <div class="sg-rule-card-foot">
            <div class="sg-rule-target-wrap">
              <span class="sg-foot-label">{{ t("目标") }}</span>
              <UiSelect
                :model-value="entry.target"
                :options="targetOptions"
                :disabled="disabled"
                class="sg-rule-target"
                :aria-label="t('目标分组')"
                @update:model-value="emit('updateEntry', index, { target: $event })"
              />
            </div>

            <div class="sg-rule-foot-actions">
              <UiSwitch
                :model-value="entry.enabled"
                :disabled="disabled"
                :label="t('启用该规则')"
                @update:model-value="emit('updateEntry', index, { enabled: $event })"
              />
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
        </template>
        <div
          v-if="showPlaceholderAt(filteredEntries.length)"
          class="sg-drop-placeholder"
          :style="{ minHeight: dragGhostHeight + 'px' }"
          aria-hidden="true"
        >
          <span class="sg-drop-placeholder-text mono">
            {{ draggedEntry?.value || t("放置于此") }}
          </span>
        </div>
      </div>
    </div>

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
                {{ t("恢复") }}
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
              <div class="flex flex-wrap items-center gap-2">
                <UiSelect
                  :model-value="templateTargetMap[pack.id] ?? 'DIRECT'"
                  :options="targetOptions"
                  class="sg-rule-target"
                  :aria-label="t('目标分组')"
                  @update:model-value="(val: string) => (templateTargetMap[pack.id] = val)"
                />
                <UiButton type="button" variant="primary" size="sm" @click="insertPack(pack)">
                  {{ t("插入") }}
                </UiButton>
              </div>
              <div class="flex flex-wrap items-center gap-1.5">
                <button type="button" class="sg-pack-action" @click="openEditTemplate(pack)">
                  <Pencil class="h-3 w-3" />
                  <span>{{ t("编辑") }}</span>
                </button>
                <button
                  v-if="pack.isPreset && pack.isModified"
                  type="button"
                  class="sg-pack-action"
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
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 12px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-entry-search {
  min-width: 180px;
  flex: 1 1 200px;
}

.sg-entry-kinds {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}

.sg-kind-pill {
  min-height: 30px;
  padding: 0 11px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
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

.sg-entry-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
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
  width: 30px;
  height: 30px;
  border: 0;
  border-radius: var(--st-r-sm);
  background: transparent;
  color: var(--st-ink-2);
  cursor: pointer;
}

.sg-entry-scroll {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 12px;
}

.sg-entry-head-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 0 2px 10px;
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

.sg-rule-card.is-dragging {
  opacity: 0.35;
}

.sg-drop-placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  padding: 10px 14px;
  border-radius: var(--st-r-lg);
  border: 1.5px dashed var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 9%, transparent);
  pointer-events: none;
  transition: opacity var(--st-t-fast) var(--st-ease);
}

.sg-drop-placeholder-text {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  color: var(--st-brand-text);
  opacity: 0.7;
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
  width: 168px;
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
  gap: 8px;
  padding: 8px 14px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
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

.sg-pack-action:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-pack-action--danger:hover {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

@media (max-width: 639px) {
  .sg-entry-scroll {
    max-height: none;
    padding: 10px;
  }

  .sg-entry-toolbar {
    padding: 10px;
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
    width: auto;
  }

  .sg-rule-foot-actions {
    width: 100%;
    justify-content: space-between;
    margin-left: 0;
  }

  .sg-rule-del-btn,
  .sg-pack-action,
  .sg-kind-pill {
    min-height: 34px;
  }

  .sg-batch-select {
    flex: 1;
    width: auto;
  }
}
</style>
