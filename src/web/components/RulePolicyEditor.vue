<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RegionAliasRule,
  RulePostprocessProfile,
  SelectorPolicyProfile,
} from "@shared/types";
import { ChevronDown, ChevronUp, Plus, Trash2 } from "lucide-vue-next";
import { computed, reactive, ref, watch } from "vue";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    modelValue: RulePostprocessProfile;
    disabled?: boolean;
  }>(),
  { disabled: false },
);

type SelectorKey = "all" | "regions" | "append" | "keep" | "none";
const SELECTOR_KEYS: SelectorKey[] = ["all", "regions", "append", "keep", "none"];

const TEMPLATE_TYPE_OPTIONS = computed(() => [
  { value: "url-test", label: t("自动测速（url-test）") },
  { value: "fallback", label: t("故障转移（fallback）") },
  { value: "load-balance", label: t("负载均衡（load-balance）") },
  { value: "select", label: t("手动选择（select）") },
]);

function parseLines(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const line of raw.split(/\r?\n/)) {
    const value = line.trim();
    if (!value || seen.has(value)) continue;
    seen.add(value);
    out.push(value);
  }
  return out;
}

function parseRegions(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const token of raw.split(/[\s,，|;；]+/)) {
    const code = token.trim().toUpperCase();
    if (!code || seen.has(code)) continue;
    seen.add(code);
    out.push(code);
  }
  return out;
}

const extraRulesText = ref((props.modelValue.extraRules ?? []).join("\n"));
watch(
  () => props.modelValue.extraRules,
  (rules) => {
    const model = (rules ?? []).map((rule) => rule.trim()).filter(Boolean);
    const current = parseLines(extraRulesText.value);
    if (model.join("\n") !== current.join("\n")) {
      extraRulesText.value = model.join("\n");
    }
  },
);

function onExtraRulesInput(value: string) {
  extraRulesText.value = value;
  props.modelValue.extraRules = parseLines(value);
}

const removedGroupsText = ref((props.modelValue.removedGroups ?? []).join("\n"));
watch(
  () => props.modelValue.removedGroups,
  (groups) => {
    const model = (groups ?? []).map((group) => group.trim()).filter(Boolean);
    const current = parseLines(removedGroupsText.value);
    if (model.join("\n") !== current.join("\n")) {
      removedGroupsText.value = model.join("\n");
    }
  },
);

function onRemovedGroupsInput(value: string) {
  removedGroupsText.value = value;
  props.modelValue.removedGroups = parseLines(value);
}

const selectorTexts = reactive<Record<SelectorKey, string>>({
  all: "",
  regions: "",
  append: "",
  keep: "",
  none: "",
});

function syncSelectorTexts(force = false) {
  for (const key of SELECTOR_KEYS) {
    const list = props.modelValue.regionSelectors[key] ?? [];
    if (force || parseLines(selectorTexts[key]).join("\n") !== list.join("\n")) {
      selectorTexts[key] = list.join("\n");
    }
  }
}
syncSelectorTexts(true);
watch(() => props.modelValue.regionSelectors, () => syncSelectorTexts(), { deep: true });

function onSelectorInput(key: SelectorKey, value: string) {
  selectorTexts[key] = value;
  props.modelValue.regionSelectors[key] = parseLines(value);
}

interface PreferredRow {
  selector: string;
  regions: string;
}
const preferredRows = ref<PreferredRow[]>([]);

function parsePreferredRows(rows: PreferredRow[]): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const row of rows) {
    const selector = row.selector.trim();
    if (!selector) continue;
    const codes = parseRegions(row.regions);
    if (!codes.length) continue;
    out[selector] = codes;
  }
  return out;
}

function preferredSignature(value: Record<string, string[]>): string {
  return JSON.stringify(
    Object.entries(value ?? {}).map(([selector, codes]) => [selector, [...codes]]),
  );
}

function syncPreferredRows(force = false) {
  const model = props.modelValue.regionSelectors.preferred ?? {};
  const current = parsePreferredRows(preferredRows.value);
  if (force || preferredSignature(current) !== preferredSignature(model)) {
    preferredRows.value = Object.entries(model).map(([selector, codes]) => ({
      selector,
      regions: (codes ?? []).join(", "),
    }));
  }
}
syncPreferredRows(true);
watch(
  () => props.modelValue.regionSelectors.preferred,
  () => syncPreferredRows(),
  { deep: true },
);

function updatePreferredRow(index: number, field: keyof PreferredRow, value: string) {
  const row = preferredRows.value[index];
  if (!row) return;
  row[field] = value;
  props.modelValue.regionSelectors.preferred = parsePreferredRows(preferredRows.value);
}

function addPreferredRow() {
  preferredRows.value.push({ selector: "", regions: "" });
}

function removePreferredRow(index: number) {
  preferredRows.value.splice(index, 1);
  props.modelValue.regionSelectors.preferred = parsePreferredRows(preferredRows.value);
}

function updateAliasToken(index: number, value: string) {
  const alias = props.modelValue.regionAliases[index];
  if (!alias) return;
  alias.token = value;
}

function updateAliasIso2(index: number, value: string) {
  const alias = props.modelValue.regionAliases[index];
  if (!alias) return;
  alias.iso2 = value.toUpperCase();
}

function addAlias() {
  props.modelValue.regionAliases.push({ token: "", iso2: "" } as RegionAliasRule);
}

function removeAlias(index: number) {
  props.modelValue.regionAliases.splice(index, 1);
}

const templateOpen = ref(false);
const advancedOpen = ref(false);

const selectorCount = computed(() =>
  SELECTOR_KEYS.reduce(
    (total, key) => total + (props.modelValue.regionSelectors[key]?.length ?? 0),
    0,
  ) +
  Object.keys(props.modelValue.regionSelectors.preferred ?? {}).length +
  (props.modelValue.regionAliases?.length ?? 0),
);

function toggleTemplate() {
  templateOpen.value = !templateOpen.value;
}

function toggleAdvanced() {
  advancedOpen.value = !advancedOpen.value;
}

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

function selectorAria(key: SelectorKey): string {
  switch (key) {
    case "all":
      return t("全量地区组选择器");
    case "regions":
      return t("仅地区组选择器");
    case "append":
      return t("追加地区组选择器");
    case "keep":
      return t("保持原样选择器");
    default:
      return t("不追加选择器");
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

const timeoutValue = computed<number | undefined>({
  get: () => {
    const value = props.modelValue.regionGroupTemplate.timeout;
    return typeof value === "number" && value > 0 ? value : undefined;
  },
  set: (value) => {
    props.modelValue.regionGroupTemplate.timeout =
      typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
  },
});

function onSelectorTextInput(key: SelectorKey, value: string) {
  onSelectorInput(key, value);
}
</script>

<template>
  <div class="space-y-3">
    <div class="st-policy-block st-settings-block space-y-3 rounded-card border border-line bg-surface p-3.5">
      <div>
        <h4 class="st-settings-block-title">{{ t("动态地区分组") }}</h4>
        <p class="st-settings-block-desc">
          {{ t("以下配置由 Subgate 网关在每次转换时根据实际订阅节点动态应用，不会写入静态规则内容") }}
        </p>
      </div>
      <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <div>
          <label class="st-label">{{ t("地区组命名格式") }}</label>
          <el-input
            v-model="modelValue.regionNamingFormat"
            :disabled="disabled"
            :aria-label="t('地区组命名格式')"
            class="mono"
            :placeholder="t('{flag} {name}节点')"
          />
          <p class="st-hint">
            {{
              t(
                "支持占位符 {flag}（国旗）、{name}（中文名）、{name_en}（英文名）、{iso}（两位代码）",
              )
            }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("兜底分组名称") }}</label>
          <el-input
            v-model="modelValue.regionFallbackName"
            :disabled="disabled"
            :aria-label="t('兜底分组名称')"
          />
          <p class="st-hint">
            {{ t("名称无法识别且无归属地信息的节点会归入该分组；关闭兜底开关后不再生成") }}
          </p>
        </div>
      </div>
      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div class="st-settings-block rounded-card border border-line bg-surface p-3">
          <div class="flex items-start justify-between gap-4">
            <div>
              <h4 class="st-settings-block-title">{{ t("生成兜底分组") }}</h4>
              <p class="st-settings-block-desc">
                {{ t("存在未识别节点时生成兜底分组；没有未识别节点时仍会自动移除") }}
              </p>
            </div>
            <UiSwitch
              v-model="modelValue.regionFallbackEnabled"
              :disabled="disabled"
              :label="t('启用兜底分组')"
            />
          </div>
        </div>
        <div class="st-settings-block rounded-card border border-line bg-surface p-3">
          <div class="flex items-start justify-between gap-4">
            <div>
              <h4 class="st-settings-block-title">{{ t("裁剪无节点的地区组") }}</h4>
              <p class="st-settings-block-desc">
                {{ t("移除当前订阅中没有节点的模板/上游地区组，以及选择器中的失效引用") }}
              </p>
            </div>
            <UiSwitch
              v-model="modelValue.regionPruneUnused"
              :disabled="disabled"
              :label="t('裁剪空地区组')"
            />
          </div>
        </div>
      </div>
    </div>

    <div class="st-policy-block st-settings-block space-y-3 rounded-card border border-line bg-surface p-3.5">
      <div class="flex items-start justify-between gap-3">
        <div>
          <h4 class="st-settings-block-title">{{ t("动态追加规则") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("每行一条带目标分组的 Clash 规则，运行时会插入到 FINAL / MATCH 之前并自动去重") }}
          </p>
        </div>
        <span class="st-pill st-pill--compact shrink-0">{{ t("动态") }}</span>
      </div>
      <el-input
        type="textarea"
        :rows="5"
        :model-value="extraRulesText"
        :disabled="disabled"
        :aria-label="t('追加规则')"
        class="mono"
        :placeholder="t('例如：DOMAIN-SUFFIX,example.com,DIRECT')"
        @update:model-value="onExtraRulesInput"
      />
      <p class="st-hint">
        {{ t("格式为规则类型,匹配内容,目标分组，例如 DOMAIN-SUFFIX,example.com,DIRECT；保存时会校验域名、网段与目标分组") }}
      </p>
    </div>

    <div class="st-policy-block st-settings-block space-y-3 rounded-card border border-line bg-surface p-3.5">
      <div class="flex items-start justify-between gap-3">
        <div>
          <h4 class="st-settings-block-title">{{ t("移除策略组") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("在 Clash / Mihomo 输出中移除指定策略组，并把引用它的规则回退到组内首个成员；支持 * 通配符，每行一个。") }}
          </p>
        </div>
        <span class="st-pill st-pill--compact shrink-0">{{ t("动态") }}</span>
      </div>
      <el-input
        type="textarea"
        :rows="4"
        :model-value="removedGroupsText"
        :disabled="disabled"
        :aria-label="t('移除策略组名称')"
        class="mono"
        :placeholder="t('例如：📺 哔哩哔哩')"
        @update:model-value="onRemovedGroupsInput"
      />
      <p class="st-hint">
        {{ t("仅影响 Clash / Mihomo 输出，静态规则内容保持不变；留空表示不移除。") }}
      </p>
    </div>

    <div class="st-policy-block st-settings-block rounded-card border border-line bg-surface p-3.5">
      <button type="button" class="st-collapse-head" :aria-expanded="templateOpen" @click="toggleTemplate">
        <div>
          <h4 class="st-settings-block-title">{{ t("地区组测速模板") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("动态生成的地区组使用该模板参数；选择 select 类型时不使用测速参数") }}
          </p>
        </div>
        <component :is="templateOpen ? ChevronUp : ChevronDown" class="h-4 w-4 shrink-0 text-ink-3" />
      </button>
      <UiCollapse :open="templateOpen">
        <div class="grid grid-cols-1 gap-4 pt-3 sm:grid-cols-2 xl:grid-cols-3">
          <div>
            <label class="st-label">{{ t("模板类型") }}</label>
            <UiSelect
              v-model="modelValue.regionGroupTemplate.type"
              :options="TEMPLATE_TYPE_OPTIONS"
              :disabled="disabled"
              :aria-label="t('地区组模板类型')"
            />
          </div>
          <div>
            <label class="st-label">{{ t("测试地址") }}</label>
            <el-input
              v-model="modelValue.regionGroupTemplate.url"
              :disabled="disabled || modelValue.regionGroupTemplate.type === 'select'"
              :aria-label="t('地区组测试地址')"
              class="mono"
              placeholder="http://www.gstatic.com/generate_204"
            />
          </div>
          <div>
            <label class="st-label">{{ t("测速间隔（秒）") }}</label>
            <el-input-number
              v-model="modelValue.regionGroupTemplate.interval"
              :disabled="disabled || modelValue.regionGroupTemplate.type === 'select'"
              :min="10"
              :max="86400"
              :step="10"
              :aria-label="t('测速间隔（秒）')"
              class="st-el-number mono"
            />
          </div>
          <div>
            <label class="st-label">{{ t("测速超时（秒）") }}</label>
            <el-input-number
              v-model="timeoutValue"
              :disabled="disabled || modelValue.regionGroupTemplate.type === 'select'"
              :min="1"
              :max="120"
              :aria-label="t('测速超时（秒）')"
              class="st-el-number mono"
            />
            <p class="st-hint">{{ t("留空使用客户端默认超时") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("测速容差（毫秒）") }}</label>
            <el-input-number
              v-model="modelValue.regionGroupTemplate.tolerance"
              :disabled="disabled || modelValue.regionGroupTemplate.type === 'select'"
              :min="0"
              :max="5000"
              :step="10"
              :aria-label="t('测速容差（毫秒）')"
              class="st-el-number mono"
            />
          </div>
        </div>
      </UiCollapse>
    </div>

    <div class="st-policy-block st-settings-block rounded-card border border-line bg-surface p-3.5">
      <button type="button" class="st-collapse-head" :aria-expanded="advancedOpen" @click="toggleAdvanced">
        <div>
          <h4 class="st-settings-block-title">{{ t("高级动态设置") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("选择器策略、偏好地区与自定义识别词（当前已配置 {count} 项）", { count: selectorCount }) }}
          </p>
        </div>
        <component :is="advancedOpen ? ChevronUp : ChevronDown" class="h-4 w-4 shrink-0 text-ink-3" />
      </button>
      <UiCollapse :open="advancedOpen">
        <div class="space-y-3 pt-3">
        <p class="st-hint">
          {{
            t(
              "按选择器名称指定地区组引用方式，每行填写一个选择器名称；未列出的选择器会按原有引用数量自动判断（引用多个地区组时追加，否则保持原样）。",
            )
          }}
        </p>
        <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div v-for="key in SELECTOR_KEYS" :key="key">
            <label class="st-label">{{ selectorLabel(key) }}</label>
            <el-input
              type="textarea"
              :autosize="{ minRows: 2, maxRows: 5 }"
              :model-value="selectorTexts[key]"
              :disabled="disabled"
              :aria-label="selectorAria(key)"
              @update:model-value="(value: string) => onSelectorTextInput(key, value)"
            />
            <p class="st-hint">{{ selectorHint(key) }}</p>
          </div>
        </div>

        <div class="st-settings-block space-y-3 rounded-card border border-line bg-surface p-3">
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div>
              <h4 class="st-settings-block-title">{{ t("偏好地区") }}</h4>
              <p class="st-settings-block-desc">
                {{
                  t(
                    "为特定选择器限定要追加的地区及顺序；配置后不再套用上面的模式，且只会追加当前订阅中实际存在的地区组",
                  )
                }}
              </p>
            </div>
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              :disabled="disabled"
              @click="addPreferredRow"
            >
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加偏好地区") }}
            </UiButton>
          </div>
          <p v-if="!preferredRows.length" class="st-hint">{{ t("还没有偏好地区规则") }}</p>
          <div v-else class="space-y-2">
            <div
              v-for="(row, index) in preferredRows"
              :key="'preferred-' + index"
              class="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]"
            >
              <el-input
                :model-value="row.selector"
                :disabled="disabled"
                :aria-label="t('选择器名称')"
                :placeholder="t('选择器名称')"
                @update:model-value="(value: string) => updatePreferredRow(index, 'selector', value)"
              />
              <el-input
                :model-value="row.regions"
                :disabled="disabled"
                :aria-label="t('偏好地区代码')"
                placeholder="TW, HK"
                class="mono"
                @update:model-value="(value: string) => updatePreferredRow(index, 'regions', value)"
              />
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :disabled="disabled"
                :aria-label="t('删除偏好地区')"
                :title="t('删除偏好地区')"
                @click="removePreferredRow(index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("删除") }}</span>
              </UiButton>
            </div>
          </div>
        </div>

        <div class="st-settings-block space-y-3 rounded-card border border-line bg-surface p-3">
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div>
              <h4 class="st-settings-block-title">{{ t("自定义地区识别词") }}</h4>
              <p class="st-settings-block-desc">
                {{
                  t(
                    "节点名称命中这些词时直接归入对应地区，优先于内置别名；适合把机场自定义命名映射到国家或地区。",
                  )
                }}
              </p>
            </div>
            <UiButton type="button" variant="quiet" size="sm" :disabled="disabled" @click="addAlias">
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加识别词") }}
            </UiButton>
          </div>
          <p v-if="!modelValue.regionAliases.length" class="st-hint">{{ t("还没有自定义识别词") }}</p>
          <div v-else class="space-y-2">
            <div
              v-for="(alias, index) in modelValue.regionAliases"
              :key="'alias-' + index"
              class="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_10rem_auto]"
            >
              <el-input
                :model-value="alias.token"
                :disabled="disabled"
                :aria-label="t('自定义识别词')"
                :placeholder="t('例如：甲骨文')"
                @update:model-value="(value: string) => updateAliasToken(index, value)"
              />
              <el-input
                :model-value="alias.iso2"
                :disabled="disabled"
                :aria-label="t('对应地区代码')"
                placeholder="US"
                maxlength="2"
                class="mono"
                @update:model-value="(value: string) => updateAliasIso2(index, value)"
              />
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :disabled="disabled"
                :aria-label="t('删除识别词')"
                :title="t('删除识别词')"
                @click="removeAlias(index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("删除") }}</span>
              </UiButton>
            </div>
          </div>
        </div>
        </div>
      </UiCollapse>
    </div>
  </div>
</template>

<style scoped>
.st-collapse-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  padding: 0;
  border: 0;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
}
.st-collapse-head:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
  border-radius: 8px;
}
.st-collapse-head > div {
  min-width: 0;
}
.st-collapse-head .st-settings-block-desc {
  margin-top: 3px;
}
@media (max-width: 639px) {
  .st-settings-section .st-policy-block.st-settings-block {
    border: 0;
    border-radius: 0;
    background: transparent;
    padding: 0;
  }
  .st-settings-section .st-policy-block.st-settings-block + .st-policy-block.st-settings-block {
    padding-top: 14px;
    border-top: 1px solid var(--st-line);
  }
  .st-settings-section .st-settings-block.rounded-card {
    border: 0;
    border-radius: 0;
    background: transparent;
    padding: 0;
  }
  .st-settings-section .st-settings-block .grid > .st-settings-block.rounded-card + .st-settings-block.rounded-card {
    border-top: 1px dashed var(--st-line);
    padding-top: 10px;
  }
  .st-collapse-head {
    min-height: 36px;
  }
}
@media (prefers-reduced-motion: no-preference) {
  .st-collapse-head :deep(.st-settings-block-title) {
    transition: color var(--st-t-fast, 0.16s) var(--st-ease, ease);
  }
  .st-collapse-head:hover :deep(.st-settings-block-title) {
    color: var(--st-brand-text);
  }
}
</style>
