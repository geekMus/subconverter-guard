<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleEntrySpec, RuleGroupSpec } from "@shared/types";
import {
  EyeOff,
  GripVertical,
  Layers,
  ListFilter,
  Pencil,
  Plus,
  Search,
  Sparkles,
  Trash2,
} from "lucide-vue-next";
import { computed, reactive, ref } from "vue";
import { groupMemberLabel } from "../../ruleCenterUi";
import {
  BUILTIN_GROUP_TARGETS,
  GROUP_KIND_OPTIONS,
  createEmptyGroup,
} from "./ruleStudio";
import { useDragAutoScroll } from "./useDragAutoScroll";
import { computeInsertSlot, slotToMoveIndex } from "./dragPlaceholder";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiSelect from "../ui/UiSelect.vue";

export type GroupFilterKey = "__all__" | "__extra__" | "__final__" | string;

const props = withDefaults(
  defineProps<{
    groups: RuleGroupSpec[];
    entries: RuleEntrySpec[];
    extraRuleCount: number;
    removedGroups: string[];
    selectedFilter: GroupFilterKey;
    disabled?: boolean;
  }>(),
  { disabled: false },
);

const emit = defineEmits<{
  "update:selectedFilter": [key: GroupFilterKey];
  createGroup: [group: RuleGroupSpec];
  updateGroup: [oldName: string, group: RuleGroupSpec];
  moveGroup: [fromIndex: number, toIndex: number];
  requestRemoveGroup: [group: RuleGroupSpec];
}>();

const searchQuery = ref("");

const finalCount = computed(
  () =>
    props.entries.filter(
      (entry) =>
        entry.kind !== "url" &&
        /^(FINAL|MATCH)(?:\s|,|$)/i.test(entry.value.trim().replace(/^\[\]/, "")),
    ).length,
);

const groupCounts = computed(() => {
  const counts = new Map<string, number>();
  for (const entry of props.entries) {
    const key = entry.target.trim();
    if (!key) continue;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return counts;
});

const removedSet = computed(() => new Set(props.removedGroups.map((g) => g.trim())));

function isMarkedRemoved(name: string): boolean {
  if (removedSet.value.has(name)) return true;
  return props.removedGroups.some((pattern) => {
    const p = pattern.trim();
    if (!p.includes("*")) return false;
    const escaped = p.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replaceAll("*", ".*");
    try {
      return new RegExp(`^${escaped}$`).test(name);
    } catch {
      return false;
    }
  });
}

const filteredGroups = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return props.groups.map((group, index) => ({ group, index }));
  return props.groups
    .map((group, index) => ({ group, index }))
    .filter(
      ({ group }) =>
        group.name.toLowerCase().includes(q) || group.kind.toLowerCase().includes(q),
    );
});

const canDragGroup = computed(() => !props.disabled && !searchQuery.value.trim());

// ---------------------------------------------------------------------------
// Drag reorder (HTML5 + Pointer for touch devices)
// ---------------------------------------------------------------------------

const dragIndex = ref<number | null>(null);
const dropInsertSlot = ref<number | null>(null);
const groupGhostHeight = ref(68);
const groupListRef = ref<HTMLElement | null>(null);
const memberListRef = ref<HTMLElement | null>(null);
const groupItemRefs = new Map<number, HTMLElement>();

const draggedGroup = computed(() =>
  dragIndex.value !== null ? props.groups[dragIndex.value] ?? null : null,
);

const draggedGroupVisIdx = computed(() => {
  if (dragIndex.value === null) return null;
  const pos = filteredGroups.value.findIndex((item) => item.index === dragIndex.value);
  return pos >= 0 ? pos : null;
});

function showGroupPlaceholderAt(slot: number): boolean {
  if (dragIndex.value === null || dropInsertSlot.value !== slot) return false;
  const fromVis = draggedGroupVisIdx.value;
  if (fromVis !== null && (slot === fromVis || slot === fromVis + 1)) return false;
  return true;
}

function setGroupRef(index: number, el: unknown) {
  if (el instanceof HTMLElement) groupItemRefs.set(index, el);
  else groupItemRefs.delete(index);
}

function captureGroupGhostHeight(index: number) {
  const el = groupItemRefs.get(index);
  if (el) {
    groupGhostHeight.value = Math.min(96, Math.max(52, Math.round(el.getBoundingClientRect().height)));
  }
}

function updateGroupDropByY(clientY: number) {
  if (dragIndex.value === null) return;
  const visible = filteredGroups.value;
  if (!visible.length) return;
  const elements = visible.map(({ index }) => ({
    index,
    el: groupItemRefs.get(index) ?? null,
  }));
  const currentVisibleSlot =
    dropInsertSlot.value !== null && showGroupPlaceholderAt(dropInsertSlot.value)
      ? dropInsertSlot.value
      : null;
  dropInsertSlot.value = computeInsertSlot(
    elements,
    clientY,
    currentVisibleSlot,
    groupGhostHeight.value + 8,
  );
}

const groupAutoScroll = useDragAutoScroll({
  getContainer: () => groupListRef.value,
  onScrollTick: (clientY) => updateGroupDropByY(clientY),
  edgePx: 68,
  maxSpeedPx: 18,
});

function commitGroupDrop() {
  const from = dragIndex.value;
  const slot = dropInsertSlot.value;
  groupAutoScroll.stop();
  dragIndex.value = null;
  dropInsertSlot.value = null;
  if (from === null || slot === null) return;
  const to = slotToMoveIndex(from, slot);
  if (to !== from) emit("moveGroup", from, to);
}

function onDragStart(index: number, event: DragEvent) {
  if (!canDragGroup.value) return;
  captureGroupGhostHeight(index);
  dragIndex.value = index;
  dropInsertSlot.value = index;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", String(index));
  }
  groupAutoScroll.start(event.clientY, true);
}

function onListDragOver(event: DragEvent) {
  if (!canDragGroup.value || dragIndex.value === null) return;
  event.preventDefault();
  groupAutoScroll.update(event.clientY);
  updateGroupDropByY(event.clientY);
}

function onListDrop(event: DragEvent) {
  if (!canDragGroup.value || dragIndex.value === null) return;
  event.preventDefault();
  commitGroupDrop();
}

function onDragEnd() {
  groupAutoScroll.stop();
  dragIndex.value = null;
  dropInsertSlot.value = null;
}

let activePointerId: number | null = null;
function onHandlePointerDown(index: number, event: PointerEvent) {
  if (!canDragGroup.value || event.pointerType === "mouse") return;
  event.preventDefault();
  event.stopPropagation();
  activePointerId = event.pointerId;
  captureGroupGhostHeight(index);
  dragIndex.value = index;
  dropInsertSlot.value = index;
  const target = event.currentTarget as HTMLElement | null;
  target?.setPointerCapture?.(event.pointerId);
  groupAutoScroll.start(event.clientY, false);
}

function onHandlePointerMove(event: PointerEvent) {
  if (activePointerId !== event.pointerId || dragIndex.value === null) return;
  groupAutoScroll.update(event.clientY);
  updateGroupDropByY(event.clientY);
}

function onHandlePointerUp(event: PointerEvent) {
  if (activePointerId !== event.pointerId) return;
  activePointerId = null;
  commitGroupDrop();
}

// ---------------------------------------------------------------------------
// Group CRUD dialog
// ---------------------------------------------------------------------------

const dialogOpen = ref(false);
const editingOriginalName = ref<string | null>(null);
const formError = ref("");
const memberDraft = ref("");
const form = reactive({
  name: "",
  kind: "select",
  members: [] as string[],
  testUrl: "",
  interval: "",
  timeout: "",
  tolerance: "",
});

const memberDragIdx = ref<number | null>(null);
const memberDropSlot = ref<number | null>(null);
const memberGhostHeight = ref(34);
const memberRowRefs = new Map<number, HTMLElement>();

function showMemberPlaceholderAt(slot: number): boolean {
  if (memberDragIdx.value === null || memberDropSlot.value !== slot) return false;
  return slot !== memberDragIdx.value && slot !== memberDragIdx.value + 1;
}

function setMemberRef(idx: number, el: unknown) {
  if (el instanceof HTMLElement) memberRowRefs.set(idx, el);
  else memberRowRefs.delete(idx);
}

function updateMemberDropByY(clientY: number) {
  if (memberDragIdx.value === null || !form.members.length) return;
  const elements = form.members.map((_, idx) => ({
    index: idx,
    el: memberRowRefs.get(idx) ?? null,
  }));
  const currentSlot =
    memberDropSlot.value !== null && showMemberPlaceholderAt(memberDropSlot.value)
      ? memberDropSlot.value
      : null;
  memberDropSlot.value = computeInsertSlot(
    elements,
    clientY,
    currentSlot,
    memberGhostHeight.value + 6,
  );
}

const memberAutoScroll = useDragAutoScroll({
  getContainer: () => memberListRef.value,
  onScrollTick: (clientY) => updateMemberDropByY(clientY),
  edgePx: 44,
  maxSpeedPx: 14,
});

function commitMemberDrop() {
  const from = memberDragIdx.value;
  const slot = memberDropSlot.value;
  memberAutoScroll.stop();
  memberDragIdx.value = null;
  memberDropSlot.value = null;
  if (from === null || slot === null) return;
  const to = slotToMoveIndex(from, slot);
  if (to === from) return;
  const [moved] = form.members.splice(from, 1);
  if (moved !== undefined) form.members.splice(to, 0, moved);
}

function onMemberDragStart(index: number, event: DragEvent) {
  const el = memberRowRefs.get(index);
  if (el) memberGhostHeight.value = Math.max(30, Math.round(el.getBoundingClientRect().height));
  memberDragIdx.value = index;
  memberDropSlot.value = index;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", String(index));
  }
  memberAutoScroll.start(event.clientY, true);
}

function onMemberListDragOver(event: DragEvent) {
  if (memberDragIdx.value === null) return;
  event.preventDefault();
  memberAutoScroll.update(event.clientY);
  updateMemberDropByY(event.clientY);
}

function onMemberListDrop(event: DragEvent) {
  if (memberDragIdx.value === null) return;
  event.preventDefault();
  commitMemberDrop();
}

function onMemberDragEnd() {
  memberAutoScroll.stop();
  memberDragIdx.value = null;
  memberDropSlot.value = null;
}

let activeMemberPointerId: number | null = null;
function onMemberHandlePointerDown(index: number, event: PointerEvent) {
  if (event.pointerType === "mouse") return;
  event.preventDefault();
  event.stopPropagation();
  const el = memberRowRefs.get(index);
  if (el) memberGhostHeight.value = Math.max(30, Math.round(el.getBoundingClientRect().height));
  activeMemberPointerId = event.pointerId;
  memberDragIdx.value = index;
  memberDropSlot.value = index;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture?.(event.pointerId);
  memberAutoScroll.start(event.clientY, false);
}

function onMemberHandlePointerMove(event: PointerEvent) {
  if (activeMemberPointerId !== event.pointerId || memberDragIdx.value === null) return;
  memberAutoScroll.update(event.clientY);
  updateMemberDropByY(event.clientY);
}

function onMemberHandlePointerUp(event: PointerEvent) {
  if (activeMemberPointerId !== event.pointerId) return;
  activeMemberPointerId = null;
  commitMemberDrop();
}

const availableMemberOptions = computed(() => {
  const current = form.name.trim();
  const seen = new Set<string>();
  const items: Array<{ label: string; value: string }> = [];
  for (const builtin of BUILTIN_GROUP_TARGETS) {
    const val = `[]${builtin}`;
    if (seen.has(val)) continue;
    seen.add(val);
    items.push({ label: builtin, value: val });
  }
  for (const g of props.groups) {
    const name = g.name.trim();
    if (!name || name === current || name === editingOriginalName.value) continue;
    const val = `[]${name}`;
    if (seen.has(val)) continue;
    seen.add(val);
    items.push({ label: name, value: val });
  }
  return items;
});

function openCreateDialog() {
  if (props.disabled) return;
  editingOriginalName.value = null;
  formError.value = "";
  memberDraft.value = "";
  const fresh = createEmptyGroup();
  form.name = fresh.name;
  form.kind = fresh.kind;
  form.members = [];
  form.testUrl = "";
  form.interval = "";
  form.timeout = "";
  form.tolerance = "";
  dialogOpen.value = true;
}

function openEditDialog(group: RuleGroupSpec) {
  if (props.disabled) return;
  editingOriginalName.value = group.name;
  formError.value = "";
  memberDraft.value = "";
  form.name = group.name;
  form.kind = group.kind || "select";
  form.members = [...(group.members ?? [])];
  form.testUrl = group.testUrl || "";
  form.interval = group.interval ? String(group.interval) : "";
  form.timeout = group.timeout ? String(group.timeout) : "";
  form.tolerance = group.tolerance ? String(group.tolerance) : "";
  dialogOpen.value = true;
}

function toggleMemberChip(value: string) {
  const idx = form.members.indexOf(value);
  if (idx >= 0) form.members.splice(idx, 1);
  else form.members.push(value);
}

function addCustomMember() {
  const val = memberDraft.value.trim();
  if (!val) return;
  if (!form.members.includes(val)) form.members.push(val);
  memberDraft.value = "";
}

function removeMemberAt(index: number) {
  form.members.splice(index, 1);
}

function parseOptionalInt(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const num = Number(trimmed);
  if (!Number.isFinite(num) || num <= 0) return null;
  return Math.round(num);
}

function saveGroup() {
  const name = form.name.trim();
  if (!name) {
    formError.value = t("请填写策略组名称");
    return;
  }
  const duplicate = props.groups.some(
    (g) => g.name.trim() === name && g.name !== editingOriginalName.value,
  );
  if (duplicate) {
    formError.value = t("已存在同名策略组");
    return;
  }
  const needsTest = form.kind !== "select";
  const group: RuleGroupSpec = {
    name,
    kind: form.kind,
    members: [...form.members],
    testUrl: needsTest ? form.testUrl.trim() || "http://www.gstatic.com/generate_204" : "",
    interval: needsTest ? parseOptionalInt(form.interval) ?? 300 : null,
    timeout: needsTest ? parseOptionalInt(form.timeout) : null,
    tolerance: form.kind === "url-test" ? parseOptionalInt(form.tolerance) : null,
    raw: "",
  };
  if (editingOriginalName.value === null) {
    emit("createGroup", group);
  } else {
    emit("updateGroup", editingOriginalName.value, group);
  }
  dialogOpen.value = false;
}

function selectFilter(key: GroupFilterKey) {
  emit("update:selectedFilter", key);
}
</script>

<template>
  <aside class="sg-group-sidebar" :aria-label="t('策略组导航')">
    <div class="sg-sidebar-head">
      <div class="sg-sidebar-title">
        <Layers class="h-3.5 w-3.5 shrink-0" />
        <span class="truncate">{{ t("策略组") }}</span>
        <span class="sg-chip-count">{{ groups.length }}</span>
      </div>
      <UiButton
        v-if="!disabled"
        type="button"
        variant="quiet"
        size="sm"
        class="sg-sidebar-add"
        :title="t('新建策略组')"
        :aria-label="t('新建策略组')"
        @click="openCreateDialog"
      >
        <Plus class="h-3.5 w-3.5" />
        <span>{{ t("新建") }}</span>
      </UiButton>
    </div>

    <div class="sg-sidebar-views">
      <button
        type="button"
        class="sg-nav-item"
        :class="{ 'is-active': selectedFilter === '__all__' }"
        @click="selectFilter('__all__')"
      >
        <ListFilter class="h-3.5 w-3.5 shrink-0" />
        <span class="flex-1 truncate text-left">{{ t("全部规则") }}</span>
        <span class="sg-chip-count">{{ entries.length + extraRuleCount }}</span>
      </button>
      <button
        type="button"
        class="sg-nav-item"
        :class="{ 'is-active': selectedFilter === '__extra__' }"
        @click="selectFilter('__extra__')"
      >
        <Sparkles class="h-3.5 w-3.5 shrink-0" />
        <span class="flex-1 truncate text-left">{{ t("动态追加") }}</span>
        <span class="sg-chip-count">{{ extraRuleCount }}</span>
      </button>
      <button
        v-if="finalCount > 0"
        type="button"
        class="sg-nav-item"
        :class="{ 'is-active': selectedFilter === '__final__' }"
        @click="selectFilter('__final__')"
      >
        <span class="sg-dot" aria-hidden="true" />
        <span class="flex-1 truncate text-left">{{ t("兜底规则") }}</span>
        <span class="sg-chip-count">{{ finalCount }}</span>
      </button>
    </div>

    <div v-if="groups.length > 5" class="sg-sidebar-search">
      <el-input
        v-model="searchQuery"
        size="small"
        clearable
        :aria-label="t('筛选策略组')"
        :placeholder="t('筛选策略组')"
      >
        <template #prefix>
          <Search class="h-3 w-3" />
        </template>
      </el-input>
    </div>

    <div
      ref="groupListRef"
      class="sg-sidebar-list"
      @dragover="onListDragOver"
      @drop="onListDrop"
    >
      <p v-if="!filteredGroups.length" class="sg-empty-tip">
        {{ groups.length ? t("没有匹配的策略组") : t("暂无策略组") }}
      </p>
      <template v-for="({ group, index }, visIdx) in filteredGroups" :key="group.name">
        <div
          v-if="showGroupPlaceholderAt(visIdx)"
          class="sg-drop-placeholder"
          :style="{ minHeight: groupGhostHeight + 'px' }"
          aria-hidden="true"
        >
          <span class="sg-drop-placeholder-text">{{ draggedGroup?.name || t("放置于此") }}</span>
        </div>
        <article
          :ref="(el) => setGroupRef(index, el)"
          class="sg-group-card"
          :class="{
            'is-active': selectedFilter === group.name,
            'is-removed': isMarkedRemoved(group.name),
            'is-dragging': dragIndex === index,
          }"
          :draggable="canDragGroup"
          @dragstart="onDragStart(index, $event)"
          @dragend="onDragEnd"
          @click="selectFilter(group.name)"
        >
        <div class="sg-group-card-top">
          <span
            v-if="canDragGroup"
            class="sg-drag-handle"
            :title="t('拖拽调整顺序')"
            :aria-label="t('拖拽调整顺序')"
            @click.stop
            @pointerdown="onHandlePointerDown(index, $event)"
            @pointermove="onHandlePointerMove"
            @pointerup="onHandlePointerUp"
            @pointercancel="onHandlePointerUp"
          >
            <GripVertical class="h-4 w-4" />
          </span>
          <div class="sg-group-card-info">
            <div class="sg-group-card-name-row">
              <span class="sg-group-card-name" :title="group.name">{{ group.name }}</span>
              <EyeOff
                v-if="isMarkedRemoved(group.name)"
                class="h-3.5 w-3.5 shrink-0 sg-removed-icon"
                :title="t('已标记在动态输出中移除')"
              />
            </div>
            <div class="sg-group-card-meta">
              <span class="mono">{{ group.kind }}</span>
              <span>·</span>
              <span>{{ t("{count} 条规则", { count: groupCounts.get(group.name) ?? 0 }) }}</span>
            </div>
          </div>
        </div>

        <div v-if="!disabled" class="sg-group-card-foot" @click.stop>
          <button
            type="button"
            class="sg-card-action"
            @click="openEditDialog(group)"
          >
            <Pencil class="h-3 w-3" />
            <span>{{ t("编辑") }}</span>
          </button>
          <button
            type="button"
            class="sg-card-action sg-card-action--danger"
            @click="emit('requestRemoveGroup', group)"
          >
            <Trash2 class="h-3 w-3" />
            <span>{{ t("删除") }}</span>
          </button>
        </div>
        </article>
      </template>
      <div
        v-if="filteredGroups.length && showGroupPlaceholderAt(filteredGroups.length)"
        class="sg-drop-placeholder"
        :style="{ minHeight: groupGhostHeight + 'px' }"
        aria-hidden="true"
      >
        <span class="sg-drop-placeholder-text">{{ draggedGroup?.name || t("放置于此") }}</span>
      </div>
    </div>

    <UiDialog
      :open="dialogOpen"
      size="md"
      :title="editingOriginalName === null ? t('新建策略组') : t('编辑策略组')"
      :description="t('配置策略组名称、类型、成员与测速参数；重命名会自动同步关联的规则和引用。')"
      @update:open="(val) => !val && (dialogOpen = false)"
    >
      <div class="space-y-3">
        <p v-if="formError" class="st-field-error" role="alert">{{ formError }}</p>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required">{{ t("分组名称") }}</label>
            <el-input
              v-model="form.name"
              :aria-label="t('分组名称')"
              :placeholder="t('例如：节点选择')"
              maxlength="60"
            />
          </div>
          <div>
            <label class="st-label st-label--required">{{ t("分组类型") }}</label>
            <UiSelect
              v-model="form.kind"
              :options="GROUP_KIND_OPTIONS"
              :aria-label="t('分组类型')"
            />
          </div>
        </div>

        <div>
          <label class="st-label">{{ t("快捷添加成员") }}</label>
          <div class="flex flex-wrap gap-1.5">
            <button
              v-for="opt in availableMemberOptions"
              :key="opt.value"
              type="button"
              class="sg-member-pick"
              :class="{ 'is-selected': form.members.includes(opt.value) }"
              @click="toggleMemberChip(opt.value)"
            >
              {{ opt.label }}
            </button>
          </div>
        </div>

        <div>
          <label class="st-label">{{ t("自定义成员或节点正则") }}</label>
          <div class="flex gap-2">
            <el-input
              v-model="memberDraft"
              class="mono flex-1"
              :aria-label="t('自定义成员或节点正则')"
              :placeholder="t('例如：.* 或 []香港节点')"
              @keyup.enter="addCustomMember"
            />
            <UiButton type="button" variant="quiet" size="sm" @click="addCustomMember">
              {{ t("添加") }}
            </UiButton>
          </div>
        </div>

        <div>
          <label class="st-label">{{ t("当前成员顺序") }} ({{ form.members.length }})</label>
          <p v-if="!form.members.length" class="st-hint">
            {{ t("尚未添加成员，保存后可按动态地区策略自动填充") }}
          </p>
          <div
            v-else
            ref="memberListRef"
            class="sg-member-list"
            @dragover="onMemberListDragOver"
            @drop="onMemberListDrop"
          >
            <template v-for="(member, idx) in form.members" :key="member + idx">
              <div
                v-if="showMemberPlaceholderAt(idx)"
                class="sg-drop-placeholder sg-drop-placeholder--sm"
                :style="{ minHeight: memberGhostHeight + 'px' }"
                aria-hidden="true"
              >
                <span class="sg-drop-placeholder-text mono">
                  {{ memberDragIdx !== null ? groupMemberLabel(form.members[memberDragIdx] ?? '') : '' }}
                </span>
              </div>
              <div
                :ref="(el) => setMemberRef(idx, el)"
                class="sg-member-row"
                :class="{ 'is-dragging': memberDragIdx === idx }"
                draggable="true"
                @dragstart="onMemberDragStart(idx, $event)"
                @dragend="onMemberDragEnd"
              >
                <span
                  class="sg-drag-handle sg-drag-handle--sm"
                  :title="t('拖拽调整顺序')"
                  @pointerdown="onMemberHandlePointerDown(idx, $event)"
                  @pointermove="onMemberHandlePointerMove"
                  @pointerup="onMemberHandlePointerUp"
                  @pointercancel="onMemberHandlePointerUp"
                >
                  <GripVertical class="h-3.5 w-3.5" />
                </span>
                <span class="mono text-xs truncate flex-1">{{ groupMemberLabel(member) }}</span>
                <button
                  type="button"
                  class="sg-card-action sg-card-action--danger sg-card-action--compact"
                  :aria-label="t('移除')"
                  @click="removeMemberAt(idx)"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </button>
              </div>
            </template>
            <div
              v-if="showMemberPlaceholderAt(form.members.length)"
              class="sg-drop-placeholder sg-drop-placeholder--sm"
              :style="{ minHeight: memberGhostHeight + 'px' }"
              aria-hidden="true"
            >
              <span class="sg-drop-placeholder-text mono">
                {{ memberDragIdx !== null ? groupMemberLabel(form.members[memberDragIdx] ?? '') : '' }}
              </span>
            </div>
          </div>
        </div>

        <div
          v-if="form.kind !== 'select'"
          class="grid grid-cols-1 gap-3 sm:grid-cols-2 pt-2 sg-divider-top"
        >
          <div class="sm:col-span-2">
            <label class="st-label">{{ t("测速地址") }}</label>
            <el-input
              v-model="form.testUrl"
              class="mono"
              :aria-label="t('测速地址')"
              placeholder="http://www.gstatic.com/generate_204"
            />
          </div>
          <div>
            <label class="st-label">{{ t("测速间隔（秒）") }}</label>
            <el-input v-model="form.interval" class="mono" :aria-label="t('测速间隔（秒）')" placeholder="300" />
          </div>
          <div v-if="form.kind === 'url-test'">
            <label class="st-label">{{ t("容差（毫秒）") }}</label>
            <el-input v-model="form.tolerance" class="mono" :aria-label="t('容差（毫秒）')" placeholder="50" />
          </div>
          <div v-else>
            <label class="st-label">{{ t("超时（毫秒）") }}</label>
            <el-input v-model="form.timeout" class="mono" :aria-label="t('超时（毫秒）')" placeholder="5000" />
          </div>
        </div>
      </div>

      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="dialogOpen = false">
          {{ t("取消") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="saveGroup">
          {{ editingOriginalName === null ? t("创建策略组") : t("保存策略组") }}
        </UiButton>
      </template>
    </UiDialog>
  </aside>
</template>

<style scoped>
.sg-group-sidebar {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
  height: 100%;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  padding: 12px;
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-sidebar-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-bottom: 8px;
  border-bottom: 1px solid var(--st-line);
}

.sg-sidebar-title {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-sidebar-add {
  min-height: 28px;
  padding: 0 9px;
  font-size: 12px;
}

.sg-sidebar-views {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.sg-nav-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: 34px;
  padding: 0 10px;
  border: 1px solid transparent;
  border-radius: var(--st-r-md);
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12.5px;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-nav-item:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-nav-item.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-dot {
  width: 7px;
  height: 7px;
  margin: 0 3px;
  border-radius: 999px;
  background: var(--st-warn);
  flex-shrink: 0;
}

.sg-sidebar-list {
  display: flex;
  flex-direction: column;
  flex: 1 1 0%;
  gap: 8px;
  overflow-y: auto;
  min-height: 0;
  padding-right: 2px;
}

.sg-empty-tip {
  padding: 16px 8px;
  text-align: center;
  font-size: 12px;
  color: var(--st-ink-3);
}

.sg-group-card {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  overflow: hidden;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), background var(--st-t-fast) var(--st-ease), opacity var(--st-t-fast) var(--st-ease);
}

.sg-group-card:hover {
  border-color: var(--st-line-2);
}

.sg-group-card.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}

.sg-group-card.is-removed {
  opacity: 0.65;
}

.sg-group-card.is-dragging {
  opacity: 0.35;
}

.sg-drop-placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  padding: 8px 10px;
  border-radius: var(--st-r-lg);
  border: 1.5px dashed var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 9%, transparent);
  pointer-events: none;
}

.sg-drop-placeholder--sm {
  padding: 4px 8px;
  border-radius: var(--st-r-md);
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

.sg-group-card-top {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 9px 10px 8px;
}

.sg-drag-handle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  width: 24px;
  height: 24px;
  margin-left: -4px;
  margin-top: -1px;
  border-radius: var(--st-r-sm);
  color: var(--st-ink-3);
  cursor: grab;
  touch-action: none;
}

.sg-drag-handle:hover {
  background: var(--st-bg-sink);
  color: var(--st-ink);
}

.sg-drag-handle:active {
  cursor: grabbing;
}

.sg-drag-handle--sm {
  width: 22px;
  height: 22px;
  margin: 0;
}

.sg-group-card-info {
  min-width: 0;
  flex: 1;
}

.sg-group-card-name-row {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.sg-group-card-name {
  min-width: 0;
  flex: 1;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
  word-break: break-word;
  line-height: 1.35;
}

.sg-removed-icon {
  color: var(--st-warn);
}

.sg-group-card-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  margin-top: 3px;
  font-size: 11px;
  color: var(--st-ink-3);
}

.sg-group-card-foot {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-card-action {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  flex: 1;
  min-height: 30px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  transition: all var(--st-t-fast) var(--st-ease);
}

.sg-card-action:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-card-action--danger:hover {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-card-action--compact {
  flex: 0 0 auto;
  width: 28px;
  min-height: 28px;
  padding: 0;
}

.sg-chip-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 18px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-family: var(--st-font-mono);
}

.sg-member-pick {
  padding: 4px 10px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
}

.sg-member-pick.is-selected {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 500;
}

.sg-member-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 180px;
  overflow-y: auto;
}

.sg-member-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-member-row.is-dragging {
  opacity: 0.35;
}

.sg-divider-top {
  border-top: 1px solid var(--st-line);
}

@media (max-width: 1023px) {
  .sg-sidebar-list {
    max-height: none;
  }

  .sg-card-action {
    min-height: 36px;
    font-size: 12px;
  }
}
</style>
