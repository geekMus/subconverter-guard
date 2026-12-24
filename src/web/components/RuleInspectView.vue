<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  EvidenceItem,
  RegionSplit,
  RuleInspection,
  RuleSummary,
} from "@shared/types";
import {
  ArrowLeft,
  BookOpenCheck,
  CheckCircle2,
  CircleAlert,
  ClipboardCheck,
  FileText,
  RefreshCw,
  ScanSearch,
  Search,
  Split,
  Upload,
  X,
} from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import { capabilityLabel, dynamicFeatureLabel, evidenceText, formatLabel, groupMemberLabel, roleLabel, ruleStatusLabel } from "../ruleCenterUi";
import UiButton from "./ui/UiButton.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    focusRuleId?: string;
  }>(),
  { focusRuleId: "" },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openRules: [];
}>();

const mode = ref<"internal" | "external">("internal");
const rules = ref<RuleSummary[]>([]);
const loadingRules = ref(true);
const rulesLoaded = ref(false);
const rulesError = ref("");
const selectedRuleId = ref("");
const analyzing = ref(false);
const analysisError = ref("");
const report = ref<RuleInspection | null>(null);

const externalName = ref("");
const externalContent = ref("");
const externalError = ref("");
const externalFileName = ref("");
const fileInput = ref<HTMLInputElement | null>(null);

const entriesOpen = ref(false);
const groupsOpen = ref(false);
const entryQuery = ref("");
const entryLimit = ref(150);

const ruleOptions = computed(() =>
  rules.value.map((rule) => ({
    value: rule.id,
    label: `${rule.name} · ${ruleStatusLabel(rule.status)}`,
  })),
);

const selectedRule = computed(
  () => rules.value.find((rule) => rule.id === selectedRuleId.value) ?? null,
);

async function loadRules() {
  loadingRules.value = true;
  rulesError.value = "";
  try {
    const result = await api.rules();
    rules.value = Array.isArray(result.rules) ? result.rules : [];
    rulesLoaded.value = true;
    if (selectedRuleId.value && !rules.value.some((rule) => rule.id === selectedRuleId.value)) {
      selectedRuleId.value = "";
    }
    if (!selectedRuleId.value && rules.value.length) {
      selectedRuleId.value = rules.value[0]?.id ?? "";
    }
  } catch (err) {
    rulesError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    loadingRules.value = false;
  }
}

async function analyzeInternal() {
  const id = selectedRuleId.value;
  if (!id || analyzing.value) return;
  analyzing.value = true;
  analysisError.value = "";
  try {
    report.value = await api.inspectRule({ ruleId: id });
    entriesOpen.value = false;
    groupsOpen.value = false;
    entryQuery.value = "";
    entryLimit.value = 150;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    analysisError.value = message;
    emit("notify", t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    analyzing.value = false;
  }
}

async function analyzeExternal() {
  if (analyzing.value) return;
  const content = externalContent.value.trim();
  if (!content) {
    externalError.value = t("请粘贴或上传待检验的规则内容");
    return;
  }
  externalError.value = "";
  analysisError.value = "";
  analyzing.value = true;
  try {
    report.value = await api.inspectRule({
      content,
      name: externalName.value.trim() || undefined,
    });
    entriesOpen.value = false;
    groupsOpen.value = false;
    entryQuery.value = "";
    entryLimit.value = 150;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    analysisError.value = message;
    emit("notify", t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    analyzing.value = false;
  }
}

function chooseExternalFile() {
  fileInput.value?.click();
}

async function onFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;
  if (file.size > 1_048_576) {
    externalError.value = t("外部规则内容不能超过 1 MB");
    return;
  }
  try {
    externalContent.value = await file.text();
    externalFileName.value = file.name;
    if (!externalName.value.trim()) externalName.value = file.name;
    externalError.value = "";
  } catch (err) {
    externalError.value = t("读取文件失败：{reason}", {
      reason: err instanceof Error ? err.message : t("未知错误"),
    });
  }
}

function clearExternal() {
  externalContent.value = "";
  externalName.value = "";
  externalFileName.value = "";
  externalError.value = "";
  report.value = null;
}

async function applyFocus(id: string) {
  if (!id) return;
  mode.value = "internal";
  if (!rulesLoaded.value) await loadRules();
  if (!rules.value.some((rule) => rule.id === id)) await loadRules();
  if (rules.value.some((rule) => rule.id === id)) {
    selectedRuleId.value = id;
    await analyzeInternal();
  }
}

watch(
  () => props.focusRuleId,
  (id) => {
    if (id) void applyFocus(id);
  },
);

onMounted(async () => {
  await loadRules();
  if (props.focusRuleId) {
    await applyFocus(props.focusRuleId);
  }
});

// ---------------------------------------------------------------------------
// Report presentation helpers (all conclusions are derived from report data)
// ---------------------------------------------------------------------------

const summary = computed(() => report.value?.summary ?? null);
const routing = computed(() => report.value?.routing ?? null);

const capabilitiesSummaryText = computed(() => {
  const list = report.value?.capabilities ?? [];
  if (!list.length) return t("未识别到常见功能特征");
  const items = list.map((item) => `${capabilityLabel(item.id)} × ${item.count}`).join("、");
  return t("识别到 {count} 类功能特征：{items}", { count: list.length, items });
});

const trafficSummary = computed(() => {
  const traffic = routing.value?.traffic;
  if (!traffic) return "";
  return t(
    "共 {total} 个启用规则项：代理 {proxy}、直连 {direct}、拦截 {reject}、未知 {unknown}",
    {
      total: traffic.total,
      proxy: traffic.proxy,
      direct: traffic.direct,
      reject: traffic.reject,
      unknown: traffic.unknown,
    },
  );
});

const finalRuleSummary = computed(() => {
  const value = routing.value;
  if (!value || !value.finalTarget) return "";
  return t("默认兜底规则指向「{target}」（{role}）", {
    target: value.finalTarget,
    role: roleLabel(value.finalRole),
  });
});

const chinaModeLabel = computed(() => {
  switch (routing.value?.chinaMode) {
    case "china_direct_proxy_split":
      return t("国内直连 · 海外代理");
    case "china_direct_default":
      return t("国内直连 · 默认直连");
    case "china_proxy":
      return t("国内走代理");
    case "global_proxy":
      return t("全局代理");
    case "global_direct":
      return t("全局直连");
    default:
      return t("未能确定");
  }
});

const chinaSummary = computed(() => {
  const value = routing.value;
  if (!value) return "";
  switch (value.chinaMode) {
    case "china_direct_proxy_split":
      return t("中国大陆流量直连，其余流量默认由「{target}」代理", {
        target: value.finalTarget || t("未设置"),
      });
    case "china_direct_default":
      return t("中国大陆流量直连，其余流量也默认直连");
    case "china_proxy":
      return t("检测到国内相关规则，但目标是代理组；请结合下方证据确认是否符合预期");
    case "global_proxy":
      return t("未检测到中国大陆分流规则，默认流量全部由「{target}」代理", {
        target: value.finalTarget || t("未设置"),
      });
    case "global_direct":
      return t("未检测到中国大陆分流规则，默认流量直连");
    default:
      return t("未能确定默认分流策略（缺少可用兜底规则或目标信息）");
  }
});

const regionSummary = computed(() => {
  const splits = routing.value?.regionSplits ?? [];
  if (!splits.length) {
    return t("未检测到按地区划分的策略组或规则；规则可能只按国家直连与默认代理进行分流");
  }
  const names = splits.map((split) => `${split.flag} ${split.nameZh}`).join("、");
  return t("检测到 {count} 个地区相关策略：{regions}", { count: splits.length, regions: names });
});

function regionKindLabel(kind: string): string {
  switch (kind) {
    case "routed":
      return t("已参与分流");
    case "selectable":
      return t("选择器可选");
    default:
      return t("仅定义分组");
  }
}

function regionKindDescription(split: RegionSplit): string {
  switch (split.kind) {
    case "routed":
      return t("规则条目或地区规则已实际指向该地区相关目标，可作为该地区用户的分流依据");
    case "selectable":
      return t("该地区分组已被选择器引用，可在客户端手动切换，但未发现自动路由规则");
    default:
      return t("仅发现地区分组定义，未发现路由规则或选择器引用");
  }
}

const targetSummary = computed(() => {
  const targets = routing.value?.targets ?? [];
  if (!targets.length) return t("没有可统计的目标分组");
  const direct = targets.filter((item) => item.role === "direct").length;
  const proxy = targets.filter((item) => item.role === "proxy").length;
  const reject = targets.filter((item) => item.role === "reject").length;
  return t("规则共引用 {total} 个目标分组：直连 {direct}、代理 {proxy}、拦截 {reject}", {
    total: targets.length,
    direct,
    proxy,
    reject,
  });
});

const analysisNote = computed(() => {
  const value = summary.value;
  if (!value) return "";
  return t(
    "分析依据：{enabled} 个启用规则项（内联规则 {inline} 条、规则集引用 {rulesets} 个、动态追加规则 {extra} 条）与 {groups} 个策略组。",
    {
      enabled: value.enabledEntries,
      inline: value.inlineCount,
      rulesets: value.rulesetCount,
      extra: value.extraCount,
      groups: value.groupCount,
    },
  );
});

const dynamicFeatureNote = computed(() => {
  const value = report.value;
  if (!value) return "";
  if (value.targetKind === "internal") {
    if (!value.summary.dynamicFeatures.length) {
      return t("这是内部动态规则：当前未启用额外的网关动态能力，仅按静态规则内容执行");
    }
    const features = value.summary.dynamicFeatures.map((feature) => dynamicFeatureLabel(feature)).join("、");
    return t("这是内部动态规则：转换时还会由 Subgate 网关动态应用：{features}；静态规则集 URL 的实际列表内容由转换链路展开。", {
      features,
    });
  }
  return t("这是外部静态规则：分析基于导入内容本身，不包含 Subgate 网关运行时动态能力；规则集 URL 按引用名称与目标分组分析。");
});

const entriesSummary = computed(() => {
  const value = summary.value;
  if (!value) return "";
  return t("共 {total} 条规则项（启用 {enabled} 条），规则集引用 {rulesets} 个，内联规则 {inline} 条，动态追加 {extra} 条", {
    total: value.totalEntries,
    enabled: value.enabledEntries,
    rulesets: value.rulesetCount,
    inline: value.inlineCount,
    extra: value.extraCount,
  });
});

const filteredEntries = computed(() => {
  const entries = report.value?.entries ?? [];
  const query = entryQuery.value.trim().toLowerCase();
  if (!query) return entries;
  return entries.filter((entry) =>
    [entry.target, entry.value, entry.ruleType, entry.sourceLabel, entry.kind, entry.role, ...(entry.tags ?? [])]
      .join(" ")
      .toLowerCase()
      .includes(query),
  );
});

const visibleEntries = computed(() => filteredEntries.value.slice(0, entryLimit.value));

function entryKindDesc(kind: string): string {
  switch (kind) {
    case "ruleset":
      return t("规则集");
    case "inline":
      return t("内联规则");
    case "extra":
      return t("动态追加");
    case "rule":
      return t("规则");
    default:
      return kind;
  }
}

function entryKindClass(kind: string): string {
  if (kind === "extra") return "st-rule-badge--dynamic";
  if (kind === "ruleset") return "st-rule-badge--url";
  if (kind === "inline") return "st-rule-badge--inline";
  return "st-rule-badge--source";
}

function entryTags(tags?: string[]): string[] {
  return (tags ?? []).map((tag) => capabilityLabel(tag));
}

function openRules() {
  emit("openRules");
}

function evidenceListText(items: EvidenceItem[]): string {
  return items.map((item) => evidenceText(item)).join("、");
}
</script>
<template>
  <div class="st-page st-settings-page st-inspect-page">
    <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
      <div class="st-card-head-main items-start">
        <span class="st-head-icon st-head-icon--violet">
          <ScanSearch class="h-3.5 w-3.5" />
        </span>
        <div class="min-w-0">
          <h2 class="st-card-title">{{ t("规则检验") }}</h2>
          <p class="st-card-meta">
            {{
              t(
                "深入解析规则条目与策略组，基于实际内容动态分析规则功能与分流策略；支持检验规则管理中编写的内部动态规则（已发布或草稿），也支持导入其他用户的静态规则。",
              )
            }}
          </p>
        </div>
      </div>
      <UiButton type="button" variant="quiet" size="sm" @click="openRules">
        <ArrowLeft class="h-3.5 w-3.5" />
        {{ t("前往规则管理") }}
      </UiButton>
    </section>

    <section class="st-card st-settings-section">
      <header class="st-settings-section-head">
        <div class="st-settings-head-main">
          <span class="st-head-icon st-head-icon--blue">
            <Search class="h-3.5 w-3.5" />
          </span>
          <div>
            <h3>{{ t("选择检验对象") }}</h3>
            <p class="st-settings-block-desc">
              {{ t("内部规则来自 Subgate 规则管理，外部规则支持粘贴、上传或导入静态规则内容") }}
            </p>
          </div>
        </div>
      </header>
      <div class="st-settings-section-body space-y-3">
        <div class="st-inspect-mode-tabs" role="tablist">
          <button
            type="button"
            role="tab"
            class="st-inspect-mode-btn"
            :class="{ active: mode === 'internal' }"
            :aria-selected="mode === 'internal'"
            @click="mode = 'internal'"
          >
            <FileText class="h-4 w-4 shrink-0" />
            <span class="flex min-w-0 flex-col items-start">
              <strong>{{ t("内部规则检验") }}</strong>
              <small>{{ t("Subgate 动态规则（草稿或已发布）") }}</small>
            </span>
          </button>
          <button
            type="button"
            role="tab"
            class="st-inspect-mode-btn"
            :class="{ active: mode === 'external' }"
            :aria-selected="mode === 'external'"
            @click="mode = 'external'"
          >
            <Upload class="h-4 w-4 shrink-0" />
            <span class="flex min-w-0 flex-col items-start">
              <strong>{{ t("外部规则检验") }}</strong>
              <small>{{ t("其他用户导入的静态规则") }}</small>
            </span>
          </button>
        </div>

        <template v-if="mode === 'internal'">
          <div v-if="loadingRules && !rulesLoaded" class="py-8 text-center text-sm text-ink-3">
            {{ t("正在加载规则列表...") }}
          </div>
          <div v-else-if="rulesError" class="flex flex-wrap items-center justify-between gap-2">
            <p class="text-sm text-danger">{{ t("加载规则失败：{error}", { error: rulesError }) }}</p>
            <UiButton type="button" variant="quiet" size="sm" @click="loadRules">
              <RefreshCw class="h-3.5 w-3.5" />
              {{ t("重新加载") }}
            </UiButton>
          </div>
          <div
            v-else-if="!rules.length"
            class="flex flex-col items-center gap-3 rounded-card border border-dashed border-line px-4 py-10 text-center"
          >
            <p class="text-sm text-ink-3">{{ t("规则库中还没有可检验的动态规则") }}</p>
            <UiButton type="button" variant="primary" size="sm" @click="openRules">
              {{ t("前往规则管理创建规则") }}
            </UiButton>
          </div>
          <div v-else class="grid grid-cols-1 items-end gap-3 md:grid-cols-[minmax(0,1fr)_auto]">
            <div>
              <label class="st-label">{{ t("选择要检验的规则") }}</label>
              <UiSelect
                v-model="selectedRuleId"
                :options="ruleOptions"
                :aria-label="t('选择要检验的规则')"
              />
              <p v-if="selectedRule" class="st-hint">
                {{
                  t("来源：{source} · 状态：{status} · 更新于 {time}", {
                    source: selectedRule.source.label || t("手动内容"),
                    status: ruleStatusLabel(selectedRule.status),
                    time: formatTime(selectedRule.updatedAt),
                  })
                }}
              </p>
            </div>
            <UiButton
              type="button"
              variant="primary"
              size="sm"
              :loading="analyzing"
              :disabled="!selectedRuleId"
              @click="analyzeInternal"
            >
              <ScanSearch class="h-3.5 w-3.5" />
              {{ t("开始检验") }}
            </UiButton>
          </div>
        </template>

        <template v-else>
          <input
            ref="fileInput"
            type="file"
            accept=".ini,.conf,.yaml,.yml,.txt,.list"
            class="hidden"
            @change="onFileChange"
          />
          <div class="grid grid-cols-1 gap-3 md:grid-cols-2">
            <div>
              <label class="st-label">{{ t("规则名称（可选）") }}</label>
              <el-input
                v-model="externalName"
                :aria-label="t('规则名称（可选）')"
                :placeholder="t('例如：其他 Subgate 用户的规则')"
                maxlength="60"
              />
            </div>
            <div class="flex flex-wrap items-end gap-2">
              <UiButton type="button" variant="quiet" size="sm" @click="chooseExternalFile">
                <Upload class="h-3.5 w-3.5" />
                {{ t("选择文件") }}
              </UiButton>
              <UiButton v-if="externalContent" type="button" variant="quiet" size="sm" @click="clearExternal">
                <X class="h-3.5 w-3.5" />
                {{ t("清空") }}
              </UiButton>
            </div>
          </div>
          <div>
            <label class="st-label st-label--required">{{ t("规则内容") }}</label>
            <el-input
              v-model="externalContent"
              type="textarea"
              :rows="8"
              class="mono"
              :aria-label="t('外部规则内容')"
              :placeholder="t('粘贴 INI、Clash YAML 或逐行规则，例如 DOMAIN-SUFFIX,example.com,Proxy')"
            />
            <p class="st-hint">
              {{
                t(
                  "支持 Subconverter / ACL4SSR INI、Clash YAML（含 rules 与 proxy-groups）以及逐行规则列表；内容上限 1 MB",
                )
              }}
            </p>
            <p v-if="externalError" class="st-field-error" role="alert">{{ externalError }}</p>
          </div>
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="st-hint">
              {{ externalFileName ? t("已读取文件：{name}", { name: externalFileName }) : "" }}
            </span>
            <UiButton
              type="button"
              variant="primary"
              size="sm"
              :loading="analyzing"
              :disabled="!externalContent.trim()"
              @click="analyzeExternal"
            >
              <ScanSearch class="h-3.5 w-3.5" />
              {{ t("开始检验") }}
            </UiButton>
          </div>
        </template>

        <el-alert
          v-if="analysisError"
          :title="t('规则检验失败：{error}', { error: analysisError })"
          type="error"
          :closable="false"
          show-icon
        />
      </div>
    </section>

    <template v-if="report">
      <section class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--violet">
              <ClipboardCheck class="h-3.5 w-3.5" />
            </span>
            <div class="min-w-0">
              <h3>{{ report.name || t("未命名规则") }}</h3>
              <p class="st-settings-block-desc">
                {{
                  report.targetKind === "internal"
                    ? t("检验对象：{kind} · 格式：{format} · 状态：{status}", {
                        kind: t("内部动态规则"),
                        format: formatLabel(report.summary.format),
                        status: ruleStatusLabel(report.status),
                      })
                    : t("检验对象：{kind} · 格式：{format}", {
                        kind: t("外部静态规则"),
                        format: formatLabel(report.summary.format),
                      })
                }}
              </p>
            </div>
          </div>
          <div class="flex flex-wrap gap-1.5">
            <span class="st-rule-badge st-rule-badge--source">
              {{ t("{count} 个启用规则项", { count: report.summary.enabledEntries }) }}
            </span>
            <span class="st-rule-badge st-rule-badge--source">
              {{ t("{count} 个策略组", { count: report.summary.groupCount }) }}
            </span>
          </div>
        </header>
        <div class="st-settings-section-body space-y-3">
          <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <div class="st-card flex items-center gap-3 p-3.5">
              <span class="st-head-icon st-head-icon--blue"><FileText class="h-3.5 w-3.5" /></span>
              <div class="min-w-0">
                <p class="text-[11px] text-ink-3">{{ t("启用规则项") }}</p>
                <p class="mono text-[18px] font-semibold leading-tight text-ink">
                  {{ report.summary.enabledEntries }} / {{ report.summary.totalEntries }}
                </p>
              </div>
            </div>
            <div class="st-card flex items-center gap-3 p-3.5">
              <span class="st-head-icon st-head-icon--teal"><BookOpenCheck class="h-3.5 w-3.5" /></span>
              <div class="min-w-0">
                <p class="text-[11px] text-ink-3">{{ t("规则集引用") }}</p>
                <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ report.summary.rulesetCount }}</p>
              </div>
            </div>
            <div class="st-card flex items-center gap-3 p-3.5">
              <span class="st-head-icon st-head-icon--amber"><Split class="h-3.5 w-3.5" /></span>
              <div class="min-w-0">
                <p class="text-[11px] text-ink-3">{{ t("默认兜底") }}</p>
                <p class="truncate text-sm font-semibold leading-tight text-ink" :title="report.summary.finalTarget || t('未设置')">
                  {{ report.summary.finalTarget || t("未设置") }}
                </p>
                <p class="text-[11px] text-ink-3">{{ roleLabel(report.summary.finalRole) }}</p>
              </div>
            </div>
            <div class="st-card flex items-center gap-3 p-3.5">
              <span class="st-head-icon st-head-icon--green"><CheckCircle2 class="h-3.5 w-3.5" /></span>
              <div class="min-w-0">
                <p class="text-[11px] text-ink-3">{{ t("动态追加规则") }}</p>
                <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ report.summary.extraCount }}</p>
              </div>
            </div>
          </div>
          <p class="st-hint">{{ analysisNote }}</p>
          <div v-if="report.summary.dynamicFeatures.length" class="flex flex-wrap items-center gap-1.5">
            <span class="st-hint">{{ t("运行时动态能力") }}：</span>
            <span
              v-for="feature in report.summary.dynamicFeatures"
              :key="feature"
              class="st-rule-badge st-rule-badge--dynamic"
            >
              {{ dynamicFeatureLabel(feature) }}
            </span>
          </div>
          <p class="st-hint">{{ dynamicFeatureNote }}</p>
          <p v-if="report.routing.finalTarget" class="text-sm text-ink">{{ finalRuleSummary }}</p>
          <p v-else class="text-sm font-medium text-warn">{{ t("未检测到 MATCH / FINAL 兜底规则") }}</p>
        </div>
      </section>

      <section class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--blue">
              <ScanSearch class="h-3.5 w-3.5" />
            </span>
            <div>
              <h3>{{ t("功能画像") }}</h3>
              <p class="st-settings-block-desc">{{ capabilitiesSummaryText }}</p>
            </div>
          </div>
        </header>
        <div class="st-settings-section-body space-y-3">
          <p v-if="!report.capabilities.length" class="st-hint">
            {{ t("未识别到常见功能特征；可展开下方规则明细查看具体内容") }}
          </p>
          <div v-else class="grid grid-cols-1 gap-2.5 md:grid-cols-2">
            <div v-for="cap in report.capabilities" :key="cap.id" class="st-inspect-cap-card">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <h4 class="st-settings-block-title">{{ capabilityLabel(cap.id) }}</h4>
                <span class="st-rule-chip">{{ t("{count} 项证据", { count: cap.count }) }}</span>
              </div>
              <div class="mt-2 flex flex-wrap gap-1.5">
                <span v-for="(ev, idx) in cap.evidence" :key="idx" class="st-rule-chip mono">
                  {{ evidenceText(ev) }}
                </span>
                <span v-if="cap.count > cap.evidence.length" class="st-rule-chip">
                  +{{ cap.count - cap.evidence.length }}
                </span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <section class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--teal">
              <Split class="h-3.5 w-3.5" />
            </span>
            <div>
              <h3>{{ t("分流策略分析") }}</h3>
              <p class="st-settings-block-desc">{{ trafficSummary }}</p>
            </div>
          </div>
        </header>
        <div class="st-settings-section-body space-y-3">
          <div class="st-inspect-strategy-card">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h4 class="st-settings-block-title">{{ t("中国大陆分流") }}</h4>
              <span class="st-rule-badge st-rule-badge--source">{{ chinaModeLabel }}</span>
            </div>
            <p class="mt-1.5 text-sm text-ink">{{ chinaSummary }}</p>
            <div
              v-if="report.routing.chinaDirect.length || report.routing.chinaProxy.length"
              class="mt-2 space-y-1.5"
            >
              <div v-if="report.routing.chinaDirect.length" class="flex flex-wrap items-center gap-1.5">
                <span class="text-xs text-ink-3">{{ t("直连证据") }}：</span>
                <span
                  v-for="(ev, idx) in report.routing.chinaDirect"
                  :key="'direct-' + idx"
                  class="st-rule-chip mono"
                >
                  {{ evidenceText(ev) }}
                </span>
              </div>
              <div v-if="report.routing.chinaProxy.length" class="flex flex-wrap items-center gap-1.5">
                <span class="text-xs text-ink-3">{{ t("代理证据") }}：</span>
                <span
                  v-for="(ev, idx) in report.routing.chinaProxy"
                  :key="'proxy-' + idx"
                  class="st-rule-chip mono"
                >
                  {{ evidenceText(ev) }}
                </span>
              </div>
            </div>
          </div>

          <div class="st-inspect-strategy-card">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h4 class="st-settings-block-title">{{ t("地区分流") }}</h4>
              <span class="st-rule-badge st-rule-badge--source">
                {{
                  report.routing.regionSplits.length
                    ? t("{count} 个地区", { count: report.routing.regionSplits.length })
                    : t("未检测到")
                }}
              </span>
            </div>
            <p class="mt-1.5 text-sm text-ink">{{ regionSummary }}</p>
            <div
              v-if="report.routing.regionSplits.length"
              class="mt-2 grid grid-cols-1 gap-2 md:grid-cols-2"
            >
              <div
                v-for="split in report.routing.regionSplits"
                :key="split.iso2"
                class="rounded-field border border-line bg-surface p-2.5"
              >
                <div class="flex flex-wrap items-center gap-2">
                  <strong class="text-sm text-ink">
                    {{ split.flag }} {{ split.nameZh }}
                    <span class="text-xs text-ink-3">{{ split.nameEn }}</span>
                  </strong>
                  <span class="st-rule-badge st-rule-badge--muted">{{ regionKindLabel(split.kind) }}</span>
                </div>
                <p class="mt-1 text-xs text-ink-3">{{ regionKindDescription(split) }}</p>
                <div v-if="split.targets.length" class="mt-1.5 flex flex-wrap items-center gap-1.5">
                  <span class="text-[11px] text-ink-3">{{ t("目标") }}：</span>
                  <span v-for="target in split.targets" :key="target" class="st-rule-chip">{{ target }}</span>
                </div>
                <div v-if="split.selectors.length" class="mt-1 flex flex-wrap items-center gap-1.5">
                  <span class="text-[11px] text-ink-3">{{ t("选择器") }}：</span>
                  <span v-for="selector in split.selectors" :key="selector" class="st-rule-chip">{{ selector }}</span>
                </div>
                <div v-if="split.evidence.length" class="mt-1.5 flex flex-wrap gap-1.5">
                  <span v-for="(ev, idx) in split.evidence" :key="idx" class="st-rule-chip mono">
                    {{ evidenceText(ev) }}
                  </span>
                </div>
              </div>
            </div>
          </div>

          <div class="st-inspect-strategy-card">
            <h4 class="st-settings-block-title">{{ t("目标分组与流量分布") }}</h4>
            <p class="mt-1.5 text-sm text-ink">{{ targetSummary }}</p>
            <div v-if="report.routing.targets.length" class="mt-2 flex flex-wrap gap-1.5">
              <span v-for="target in report.routing.targets" :key="target.target" class="st-rule-chip">
                {{ target.target }} · {{ roleLabel(target.role) }} · {{ t("{count} 项", { count: target.count }) }}
                <template v-if="target.groupKind"> · {{ target.groupKind }}</template>
              </span>
            </div>
          </div>
        </div>
      </section>

      <section class="st-card st-settings-section">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--amber">
              <FileText class="h-3.5 w-3.5" />
            </span>
            <div class="min-w-0">
              <h3>{{ t("规则明细与结构") }}</h3>
              <p class="st-settings-block-desc">{{ entriesSummary }}</p>
            </div>
          </div>
          <div class="flex flex-wrap gap-2">
            <UiButton type="button" variant="quiet" size="sm" @click="entriesOpen = !entriesOpen">
              {{ entriesOpen ? t("收起规则明细") : t("展开规则明细") }}
            </UiButton>
            <UiButton v-if="report.groups.length" type="button" variant="quiet" size="sm" @click="groupsOpen = !groupsOpen">
              {{ groupsOpen ? t("收起策略组") : t("查看策略组") }}
            </UiButton>
          </div>
        </header>
        <div class="st-settings-section-body space-y-3">
          <template v-if="entriesOpen">
            <div class="flex flex-wrap items-center gap-2">
              <el-input
                v-model="entryQuery"
                :aria-label="t('搜索规则明细')"
                :placeholder="t('按目标分组、规则内容或类型筛选')"
                clearable
                class="max-w-md"
              />
              <span class="st-hint">
                {{ t("显示 {shown} / {total} 条", { shown: visibleEntries.length, total: filteredEntries.length }) }}
              </span>
              <span v-if="report.summary.entriesTruncated" class="st-hint">
                {{ t("规则内容较大，仅返回前 {max} 条明细", { max: 400 }) }}
              </span>
            </div>
            <p v-if="!visibleEntries.length" class="st-hint">{{ t("没有匹配的规则明细") }}</p>
            <div v-else class="st-inspect-entries">
              <div v-for="entry in visibleEntries" :key="entry.id" class="st-inspect-entry">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="st-rule-badge" :class="entryKindClass(entry.kind)">
                    {{ entryKindDesc(entry.kind) }}
                  </span>
                  <span class="st-rule-chip">{{ t("目标") }}: {{ entry.target || t("无") }}</span>
                  <span class="st-rule-chip">{{ roleLabel(entry.role) }}</span>
                  <span v-if="!entry.enabled" class="st-rule-badge st-rule-badge--muted">
                    {{ t("已停用") }}
                  </span>
                  <span v-for="tag in entryTags(entry.tags)" :key="tag" class="st-rule-chip">{{ tag }}</span>
                </div>
                <p class="mt-1.5 break-all text-xs text-ink-2 mono">{{ entry.value }}</p>
              </div>
            </div>
            <UiButton
              v-if="visibleEntries.length < filteredEntries.length"
              type="button"
              variant="quiet"
              size="sm"
              @click="entryLimit += 150"
            >
              {{ t("显示更多") }}
            </UiButton>
          </template>
          <template v-if="groupsOpen">
            <div class="grid grid-cols-1 gap-2 md:grid-cols-2">
              <div v-for="group in report.groups" :key="group.name" class="st-rule-group">
                <div class="flex flex-wrap items-center gap-2">
                  <strong class="st-rule-group-name">{{ group.name }}</strong>
                  <span class="st-rule-badge st-rule-badge--muted">{{ group.kind }}</span>
                  <span class="st-rule-chip">{{ roleLabel(group.role) }}</span>
                </div>
                <div v-if="group.members.length" class="mt-1.5 flex flex-wrap gap-1">
                  <span
                    v-for="(member, idx) in group.members.slice(0, 6)"
                    :key="idx"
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
          </template>
          <p v-if="!entriesOpen && !groupsOpen" class="st-hint">
            {{ t("展开后可查看逐条规则、目标分组、角色与功能标签") }}
          </p>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped>
.st-inspect-page {
  gap: 12px;
}
.st-inspect-page .st-settings-section-head {
  flex-wrap: wrap;
  align-items: flex-start;
}
.st-inspect-mode-tabs {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.st-inspect-mode-btn {
  display: flex;
  align-items: center;
  gap: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 10px 12px;
  text-align: left;
  color: var(--st-ink-2);
  cursor: pointer;
  min-height: 52px;
}
.st-inspect-mode-btn strong {
  font-size: 13px;
  font-weight: 600;
}
.st-inspect-mode-btn small {
  font-size: 11px;
  color: var(--st-ink-3);
}
.st-inspect-mode-btn:hover {
  border-color: var(--st-brand-line);
}
.st-inspect-mode-btn.active {
  border-color: var(--st-brand);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-inspect-cap-card {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 12px;
  min-width: 0;
}
.st-inspect-strategy-card {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  padding: 12px;
  min-width: 0;
}
.st-inspect-entries {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.st-inspect-entry {
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  padding: 8px 10px;
  min-width: 0;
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
.st-rule-badge--source {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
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
@media (max-width: 639px) {
  .st-inspect-mode-tabs {
    grid-template-columns: 1fr;
  }
}
</style>
