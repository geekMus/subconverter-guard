<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RegionAliasRule,
  RuleGroupSpec,
  RulePostprocessProfile,
} from "@shared/types";
import { ChevronDown, ChevronUp, Plus, Sparkles, Trash2 } from "lucide-vue-next";
import { computed, nextTick, ref } from "vue";
import { formatRegionPreview } from "./ruleStudio";
import UiButton from "../ui/UiButton.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiSwitch from "../ui/UiSwitch.vue";

type SelectorKey = "all" | "regions" | "append" | "keep" | "none";
const SELECTOR_KEYS: SelectorKey[] = ["all", "regions", "append", "keep", "none"];

const props = withDefaults(
  defineProps<{
    modelValue: RulePostprocessProfile;
    groups: RuleGroupSpec[];
    disabled?: boolean;
  }>(),
  { disabled: false },
);

const emit = defineEmits<{
  validate: [];
}>();

interface FocusableInput {
  focus?: () => void;
}
const aliasTokenRefs = new Map<number, FocusableInput>();
function setAliasTokenRef(index: number, el: unknown) {
  if (el && typeof el === "object" && "focus" in el) {
    aliasTokenRefs.set(index, el as FocusableInput);
  } else {
    aliasTokenRefs.delete(index);
  }
}

const templateOpen = ref(false);
const aliasesOpen = ref(false);
const advancedRemovedOpen = ref(false);

const TEMPLATE_TYPE_OPTIONS = computed(() => [
  { value: "url-test", label: t("自动测速（url-test）") },
  { value: "fallback", label: t("故障转移（fallback）") },
  { value: "load-balance", label: t("负载均衡（load-balance）") },
  { value: "select", label: t("手动选择（select）") },
]);

const regionPreviewList = computed(() =>
  formatRegionPreview(
    props.modelValue.regionNamingFormat,
    props.modelValue.regionFallbackName,
    props.modelValue.regionFallbackEnabled,
  ),
);

const groupNames = computed(() => props.groups.map((g) => g.name.trim()).filter(Boolean));
const groupOptions = computed(() => groupNames.value.map((name) => ({ label: name, value: name })));

// ---------------------------------------------------------------------------
// Removed groups visual checklist + wildcard patterns
// ---------------------------------------------------------------------------

function isGroupRemoved(name: string): boolean {
  return props.modelValue.removedGroups.includes(name);
}

function toggleRemovedGroup(name: string) {
  if (props.disabled) return;
  const list = props.modelValue.removedGroups;
  const idx = list.indexOf(name);
  if (idx >= 0) list.splice(idx, 1);
  else list.push(name);
  emit("validate");
}

const customRemovedPatterns = computed(() => {
  const known = new Set(groupNames.value);
  return props.modelValue.removedGroups.filter((item) => !known.has(item));
});

const patternDraft = ref("");
function addCustomRemovedPattern() {
  const val = patternDraft.value.trim();
  if (!val || props.disabled) return;
  if (!props.modelValue.removedGroups.includes(val)) {
    props.modelValue.removedGroups.push(val);
    emit("validate");
  }
  patternDraft.value = "";
}

function removeCustomPattern(val: string) {
  const idx = props.modelValue.removedGroups.indexOf(val);
  if (idx >= 0) {
    props.modelValue.removedGroups.splice(idx, 1);
    emit("validate");
  }
}

// ---------------------------------------------------------------------------
// Region selectors visual assignment
// ---------------------------------------------------------------------------

function selectorLabel(key: SelectorKey): string {
  switch (key) {
    case "all":
      return t("全量地区组（all）");
    case "regions":
      return t("仅地区组（regions）");
    case "append":
      return t("追加地区组（append）");
    case "keep":
      return t("保持原样（keep）");
    default:
      return t("不追加（none）");
  }
}

function selectorHint(key: SelectorKey): string {
  switch (key) {
    case "all":
      return t("在保留原有成员的基础上引用全部地区组（含非空兜底分组）");
    case "regions":
      return t("将成员替换为当前全部地区组（含非空兜底分组），移除其他引用");
    case "append":
      return t("在保留原有成员的基础上追加当前地区组（不含兜底分组）");
    case "keep":
      return t("保持选择器原有成员不变，不自动增删地区组引用");
    default:
      return t("不处理该选择器的地区引用（空组裁剪仍可能移除失效引用）");
  }
}

function toggleSelectorGroup(key: SelectorKey, name: string) {
  if (props.disabled) return;
  const list = props.modelValue.regionSelectors[key];
  const idx = list.indexOf(name);
  if (idx >= 0) {
    list.splice(idx, 1);
    emit("validate");
    return;
  }
  // Ensure a group lives in one selector policy bucket at a time for clarity
  for (const other of SELECTOR_KEYS) {
    if (other === key) continue;
    const otherList = props.modelValue.regionSelectors[other];
    const otherIdx = otherList.indexOf(name);
    if (otherIdx >= 0) otherList.splice(otherIdx, 1);
  }
  list.push(name);
  emit("validate");
}

function assignedSelectorFor(name: string): SelectorKey | null {
  for (const key of SELECTOR_KEYS) {
    if (props.modelValue.regionSelectors[key].includes(name)) return key;
  }
  return null;
}

const preferredEntries = computed(() =>
  Object.entries(props.modelValue.regionSelectors.preferred ?? {}).map(([selector, codes]) => ({
    selector,
    regions: (codes ?? []).join(", "),
  })),
);

const newPreferredSelector = ref("");
const newPreferredRegions = ref("");
function addPreferred() {
  const selector = newPreferredSelector.value.trim();
  const codes = newPreferredRegions.value
    .split(/[\s,，|;；]+/)
    .map((c) => c.trim().toUpperCase())
    .filter(Boolean);
  if (!selector || !codes.length || props.disabled) return;
  props.modelValue.regionSelectors.preferred = {
    ...(props.modelValue.regionSelectors.preferred ?? {}),
    [selector]: codes,
  };
  newPreferredSelector.value = "";
  newPreferredRegions.value = "";
  emit("validate");
}

function removePreferred(selector: string) {
  const next = { ...(props.modelValue.regionSelectors.preferred ?? {}) };
  delete next[selector];
  props.modelValue.regionSelectors.preferred = next;
  emit("validate");
}

// ---------------------------------------------------------------------------
// Speed test template & aliases
// ---------------------------------------------------------------------------

const timeoutValue = computed<string>({
  get: () => {
    const v = props.modelValue.regionGroupTemplate.timeout;
    return typeof v === "number" && v > 0 ? String(v) : "";
  },
  set: (raw) => {
    const num = Number(raw);
    props.modelValue.regionGroupTemplate.timeout =
      raw.trim() && Number.isFinite(num) && num > 0 ? Math.round(num) : null;
  },
});

const intervalValue = computed<string>({
  get: () => String(props.modelValue.regionGroupTemplate.interval ?? 300),
  set: (raw) => {
    const num = Number(raw);
    if (Number.isFinite(num) && num > 0) {
      props.modelValue.regionGroupTemplate.interval = Math.round(num);
    }
  },
});

const toleranceValue = computed<string>({
  get: () => String(props.modelValue.regionGroupTemplate.tolerance ?? 50),
  set: (raw) => {
    const num = Number(raw);
    if (Number.isFinite(num) && num >= 0) {
      props.modelValue.regionGroupTemplate.tolerance = Math.round(num);
    }
  },
});

function addAlias() {
  const nextIndex = props.modelValue.regionAliases.length;
  props.modelValue.regionAliases.push({ token: "", iso2: "" } as RegionAliasRule);
  void nextTick(() => {
    aliasTokenRefs.get(nextIndex)?.focus?.();
  });
}

function removeAlias(index: number) {
  props.modelValue.regionAliases.splice(index, 1);
  emit("validate");
}
</script>

<template>
  <div class="space-y-3">
    <section class="sg-dyn-card">
      <div class="flex items-start gap-2.5">
        <span class="st-head-icon st-head-icon--violet shrink-0">
          <Sparkles class="h-3.5 w-3.5" />
        </span>
        <div>
          <h4 class="st-settings-block-title">{{ t("动态地区分组") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("以下配置由 Subgate 网关在每次转换时根据实际订阅节点动态应用，不会写入静态规则内容") }}
          </p>
        </div>
      </div>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 mt-3">
        <div>
          <label class="st-label">{{ t("地区组命名格式") }}</label>
          <el-input
            v-model="modelValue.regionNamingFormat"
            :disabled="disabled"
            class="mono"
            :aria-label="t('地区组命名格式')"
            placeholder="{flag} {name}"
            @blur="emit('validate')"
          />
        </div>
        <div>
          <label class="st-label">{{ t("兜底分组名称") }}</label>
          <el-input
            v-model="modelValue.regionFallbackName"
            :disabled="disabled"
            :aria-label="t('兜底分组名称')"
            @blur="emit('validate')"
          />
        </div>
      </div>

      <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
        <span class="text-[11px] text-ink-3 mr-1">{{ t("实时预览：") }}</span>
        <span v-for="chip in regionPreviewList" :key="chip" class="sg-preview-chip">
          {{ chip }}
        </span>
      </div>

      <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 mt-3">
        <div class="sg-dyn-switch-row">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("生成兜底分组") }}</p>
            <p class="text-[11px] text-ink-3">{{ t("存在未识别节点时生成兜底分组") }}</p>
          </div>
          <UiSwitch
            v-model="modelValue.regionFallbackEnabled"
            :disabled="disabled"
            :label="t('启用兜底分组')"
            @update:model-value="emit('validate')"
          />
        </div>
        <div class="sg-dyn-switch-row">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("裁剪无节点的地区组") }}</p>
            <p class="text-[11px] text-ink-3">{{ t("自动移除当前订阅中无节点的空组") }}</p>
          </div>
          <UiSwitch
            v-model="modelValue.regionPruneUnused"
            :disabled="disabled"
            :label="t('裁剪空地区组')"
            @update:model-value="emit('validate')"
          />
        </div>
      </div>
    </section>

    <section class="sg-dyn-card">
      <div class="flex items-start justify-between gap-2">
        <div>
          <h4 class="st-settings-block-title">{{ t("动态隐藏 / 移除策略组") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("直接勾选要在 Clash / Mihomo 输出中移除的策略组，引用它的规则会自动回退到组内首个成员。") }}
          </p>
        </div>
        <span v-if="modelValue.removedGroups.length" class="st-pill st-pill--compact shrink-0">
          {{ modelValue.removedGroups.length }}
        </span>
      </div>

      <div class="sg-dyn-switch-row mt-2.5">
        <div>
          <p class="text-xs font-medium text-ink">{{ t("移除仅含 DIRECT 的策略组") }}</p>
          <p class="text-[11px] text-ink-3">
            {{ t("成员全部为 DIRECT 的策略组不再输出，引用它的成员与规则自动改指 DIRECT。") }}
          </p>
        </div>
        <UiSwitch
          v-model="modelValue.dropDirectOnlyGroups"
          :disabled="disabled"
          :label="t('移除仅含 DIRECT 的策略组')"
          @update:model-value="emit('validate')"
        />
      </div>

      <div v-if="groupNames.length" class="mt-2.5 flex flex-wrap gap-1.5">
        <button
          v-for="name in groupNames"
          :key="name"
          type="button"
          class="sg-toggle-chip"
          :class="{ 'is-danger': isGroupRemoved(name) }"
          :disabled="disabled"
          @click="toggleRemovedGroup(name)"
        >
          {{ name }}
        </button>
      </div>
      <p v-else class="st-hint mt-2">{{ t("当前规则未定义策略组，可展开下方高级通配符") }}</p>

      <div class="mt-2.5 pt-2.5 border-t border-line">
        <button
          type="button"
          class="sg-collapse-head"
          :aria-expanded="advancedRemovedOpen"
          @click="advancedRemovedOpen = !advancedRemovedOpen"
        >
          <span class="text-xs font-medium text-ink-2">{{ t("自定义名称或 * 通配符") }}</span>
          <ChevronUp v-if="advancedRemovedOpen" class="h-3.5 w-3.5 shrink-0 text-ink-3" />
          <ChevronDown v-else class="h-3.5 w-3.5 shrink-0 text-ink-3" />
        </button>
        <UiCollapse :open="advancedRemovedOpen">
          <div class="space-y-2 pt-2">
          <div v-if="!disabled" class="flex gap-2">
            <el-input
              v-model="patternDraft"
              size="small"
              class="mono flex-1"
              :aria-label="t('自定义移除规则')"
              :placeholder="t('例如：*广告*')"
              @keyup.enter="addCustomRemovedPattern"
            />
            <UiButton type="button" variant="quiet" size="sm" @click="addCustomRemovedPattern">
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加") }}
            </UiButton>
          </div>
          <div v-if="customRemovedPatterns.length" class="flex flex-wrap gap-1.5">
            <span v-for="pat in customRemovedPatterns" :key="pat" class="sg-tag-chip mono">
              {{ pat }}
              <button
                v-if="!disabled"
                type="button"
                class="ml-1 text-ink-3 hover:text-danger"
                :aria-label="t('移除')"
                @click="removeCustomPattern(pat)"
              >
                ×
              </button>
            </span>
          </div>
        </div>
        </UiCollapse>
      </div>
    </section>

    <section class="sg-dyn-card">
      <div>
        <h4 class="st-settings-block-title">{{ t("选择器地区组策略") }}</h4>
        <p class="st-settings-block-desc">
          {{ t("点选策略组标签分配动态地区引用方式，无需手敲组名。") }}
        </p>
      </div>

      <div class="mt-3 space-y-3">
        <div v-for="key in SELECTOR_KEYS" :key="key" class="sg-selector-bucket">
          <div class="flex items-center justify-between gap-2">
            <span class="text-xs font-semibold text-ink">{{ selectorLabel(key) }}</span>
            <span class="text-[11px] text-ink-3">{{ modelValue.regionSelectors[key].length }}</span>
          </div>
          <p class="text-[11px] text-ink-3 mt-0.5">{{ selectorHint(key) }}</p>
          <div v-if="groupNames.length" class="mt-2 flex flex-wrap gap-1.5">
            <button
              v-for="name in groupNames"
              :key="key + '-' + name"
              type="button"
              class="sg-toggle-chip sg-toggle-chip--sm"
              :class="{
                'is-active': modelValue.regionSelectors[key].includes(name),
                'is-muted': assignedSelectorFor(name) !== null && assignedSelectorFor(name) !== key,
              }"
              :disabled="disabled"
              @click="toggleSelectorGroup(key, name)"
            >
              {{ name }}
            </button>
          </div>
        </div>
      </div>

      <div class="mt-3 pt-3 border-t border-line space-y-2">
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold text-ink">{{ t("首选地区顺序（preferred）") }}</span>
        </div>
        <div v-if="!disabled" class="flex flex-wrap gap-2">
          <UiSelect
            v-model="newPreferredSelector"
            :options="groupOptions"
            class="w-40"
            :aria-label="t('选择器名称')"
          />
          <el-input
            v-model="newPreferredRegions"
            size="small"
            class="mono flex-1 min-w-[140px]"
            :aria-label="t('地区代码')"
            placeholder="HK, SG, JP, US"
            @keyup.enter="addPreferred"
          />
          <UiButton type="button" variant="quiet" size="sm" @click="addPreferred">
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加") }}
          </UiButton>
        </div>
        <div v-if="preferredEntries.length" class="space-y-1.5">
          <div v-for="row in preferredEntries" :key="row.selector" class="sg-pref-row">
            <span class="text-xs font-medium text-ink truncate">{{ row.selector }}</span>
            <span class="mono text-xs text-ink-3 flex-1 truncate">{{ row.regions }}</span>
            <button
              v-if="!disabled"
              type="button"
              class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-ink-3 hover:text-danger"
              :aria-label="t('移除')"
              @click="removePreferred(row.selector)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("移除") }}</span>
            </button>
          </div>
        </div>
      </div>
    </section>

    <section class="sg-dyn-card">
      <button type="button" class="sg-collapse-head" :aria-expanded="templateOpen" @click="templateOpen = !templateOpen">
        <div>
          <h4 class="st-settings-block-title">{{ t("地区组测速模板") }}</h4>
          <p class="st-settings-block-desc">{{ t("动态生成的地区组默认使用以下测速参数") }}</p>
        </div>
        <ChevronUp v-if="templateOpen" class="h-4 w-4 shrink-0 text-ink-3" />
        <ChevronDown v-else class="h-4 w-4 shrink-0 text-ink-3" />
      </button>
      <UiCollapse :open="templateOpen">
        <div class="grid grid-cols-1 gap-3 pt-3 sm:grid-cols-2">
        <div>
          <label class="st-label">{{ t("测速类型") }}</label>
          <UiSelect
            v-model="modelValue.regionGroupTemplate.type"
            :options="TEMPLATE_TYPE_OPTIONS"
            :disabled="disabled"
            :aria-label="t('测速类型')"
            @update:model-value="emit('validate')"
          />
        </div>
        <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
          <label class="st-label">{{ t("测速地址") }}</label>
          <el-input
            v-model="modelValue.regionGroupTemplate.url"
            :disabled="disabled"
            class="mono"
            :aria-label="t('测速地址')"
            placeholder="http://www.gstatic.com/generate_204"
            @blur="emit('validate')"
          />
        </div>
        <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
          <label class="st-label">{{ t("测速间隔（秒）") }}</label>
          <el-input v-model="intervalValue" :disabled="disabled" class="mono" :aria-label="t('测速间隔（秒）')" @blur="emit('validate')" />
        </div>
        <div v-if="modelValue.regionGroupTemplate.type === 'url-test'">
          <label class="st-label">{{ t("容差（毫秒）") }}</label>
          <el-input v-model="toleranceValue" :disabled="disabled" class="mono" :aria-label="t('容差（毫秒）')" @blur="emit('validate')" />
        </div>
        <div v-else-if="modelValue.regionGroupTemplate.type !== 'select'">
          <label class="st-label">{{ t("超时（毫秒）") }}</label>
          <el-input v-model="timeoutValue" :disabled="disabled" class="mono" :aria-label="t('超时（毫秒）')" @blur="emit('validate')" />
        </div>
      </div>
      </UiCollapse>
    </section>

    <section class="sg-dyn-card">
      <button type="button" class="sg-collapse-head" :aria-expanded="aliasesOpen" @click="aliasesOpen = !aliasesOpen">
        <div>
          <h4 class="st-settings-block-title">{{ t("自定义地区识别词") }}</h4>
          <p class="st-settings-block-desc">{{ t("补充自定义节点关键词到 ISO2 国家/地区代码的映射") }}</p>
        </div>
        <ChevronUp v-if="aliasesOpen" class="h-4 w-4 shrink-0 text-ink-3" />
        <ChevronDown v-else class="h-4 w-4 shrink-0 text-ink-3" />
      </button>
      <UiCollapse :open="aliasesOpen">
        <div class="space-y-2 pt-3">
        <div v-for="(alias, idx) in modelValue.regionAliases" :key="idx" class="flex items-center gap-2">
          <el-input
            :ref="(el: unknown) => setAliasTokenRef(idx, el)"
            v-model="alias.token"
            :disabled="disabled"
            size="small"
            class="flex-1"
            :aria-label="t('关键词')"
            :placeholder="t('例如：狮城')"
            @blur="emit('validate')"
          />
          <el-input
            :model-value="alias.iso2"
            :disabled="disabled"
            size="small"
            class="w-24 mono"
            maxlength="2"
            :aria-label="t('ISO2 代码')"
            placeholder="SG"
            @update:model-value="(val: string) => (alias.iso2 = val.toUpperCase())"
            @blur="emit('validate')"
          />
          <UiButton
            v-if="!disabled"
            type="button"
            variant="quiet"
            size="sm"
            :aria-label="t('删除')"
            @click="removeAlias(idx)"
          >
            <Trash2 class="h-3.5 w-3.5" />
            <span>{{ t("删除") }}</span>
          </UiButton>
        </div>
        <UiButton v-if="!disabled" type="button" variant="quiet" size="sm" @click="addAlias">
          <Plus class="h-3.5 w-3.5" />
          {{ t("添加识别词") }}
        </UiButton>
      </div>
      </UiCollapse>
    </section>
  </div>
</template>

<style scoped>
.sg-dyn-card {
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  padding: 14px;
}

.sg-preview-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 9px;
  border-radius: 999px;
  border: 1px solid var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-ink);
  font-size: 11px;
}

.sg-dyn-switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-toggle-chip {
  display: inline-flex;
  align-items: center;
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

.sg-toggle-chip--sm {
  min-height: 26px;
  padding: 0 9px;
  font-size: 11px;
}

.sg-toggle-chip:hover:not(:disabled) {
  border-color: var(--st-brand-line);
}

.sg-toggle-chip.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-toggle-chip.is-danger {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
  text-decoration: line-through;
}

.sg-toggle-chip.is-muted {
  opacity: 0.45;
}

.sg-toggle-chip:disabled {
  cursor: not-allowed;
}

.sg-tag-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: var(--st-r-sm);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  font-size: 12px;
}

.sg-selector-bucket {
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-pref-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-collapse-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  padding: 0;
  border: 0;
  background: transparent;
  text-align: left;
  cursor: pointer;
}
</style>
