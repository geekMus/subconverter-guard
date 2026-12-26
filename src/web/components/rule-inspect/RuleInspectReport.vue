<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RegionSplit, RuleInspection } from "@shared/types";
import {
  Apple,
  BookOpenCheck,
  ChevronDown,
  ChevronUp,
  Clapperboard,
  ClipboardCheck,
  Cloud,
  Download,
  FileText,
  Flag,
  Gamepad2,
  Globe,
  ListPlus,
  MapPin,
  MessageCircle,
  Monitor,
  Music,
  Network,
  Route,
  Search,
  ShieldBan,
  Sparkles,
  Split,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import type { Component } from "vue";
import {
  capabilityLabel,
  dynamicFeatureLabel,
  evidenceText,
  formatLabel,
  groupMemberLabel,
  roleLabel,
  ruleStatusLabel,
} from "../../ruleCenterUi";
import UiCollapse from "../ui/UiCollapse.vue";
import "./rule-inspect.css";

const props = defineProps<{
  report: RuleInspection;
}>();

const summary = computed(() => props.report.summary);
const routing = computed(() => props.report.routing);
const isInternal = computed(() => props.report.targetKind === "internal");

const formatLine = computed(() => {
  const format = formatLabel(summary.value.format);
  if (isInternal.value) {
    return t("格式：{format} · 状态：{status}", {
      format,
      status: ruleStatusLabel(props.report.status),
    });
  }
  return t("格式：{format}", { format });
});

const capabilitiesSummaryText = computed(() => {
  const list = props.report.capabilities ?? [];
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

const chinaModeTone = computed(() => {
  switch (routing.value?.chinaMode) {
    case "china_direct_proxy_split":
    case "global_proxy":
      return "ri-badge--brand";
    case "china_direct_default":
    case "global_direct":
      return "ri-badge--ok";
    case "china_proxy":
      return "ri-badge--warn";
    default:
      return "ri-badge--muted";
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

function regionKindTone(kind: string): string {
  switch (kind) {
    case "routed":
      return "ri-badge--ok";
    case "selectable":
      return "ri-badge--brand";
    default:
      return "ri-badge--muted";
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
  if (isInternal.value) {
    if (!summary.value.dynamicFeatures.length) {
      return t("这是 Subgate 托管规则：当前未启用额外的网关动态能力，仅按静态规则内容执行");
    }
    const features = summary.value.dynamicFeatures
      .map((feature) => dynamicFeatureLabel(feature))
      .join("、");
    return t(
      "这是 Subgate 托管规则：转换时还会由 Subgate 网关动态应用：{features}；静态规则集 URL 的实际列表内容由转换链路展开。",
      { features },
    );
  }
  return t("这是静态规则：分析基于实际规则内容本身，不包含 Subgate 网关运行时动态能力；规则集 URL 按引用名称与目标分组分析。");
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

const groupsSummary = computed(() => {
  const groups = props.report.groups ?? [];
  if (!groups.length) return t("未检测到策略组");
  const proxy = groups.filter((group) => group.role === "proxy").length;
  const direct = groups.filter((group) => group.role === "direct").length;
  const reject = groups.filter((group) => group.role === "reject").length;
  return t("共 {total} 个策略组：代理 {proxy}、直连 {direct}、拦截 {reject}", {
    total: groups.length,
    proxy,
    direct,
    reject,
  });
});

const CAPABILITY_META: Record<string, { icon: Component; tone: string }> = {
  adblock: { icon: ShieldBan, tone: "rose" },
  streaming: { icon: Clapperboard, tone: "violet" },
  ai: { icon: Sparkles, tone: "sky" },
  telegram: { icon: MessageCircle, tone: "brand" },
  microsoft: { icon: Monitor, tone: "sky" },
  apple: { icon: Apple, tone: "amber" },
  google: { icon: Globe, tone: "brand" },
  gaming: { icon: Gamepad2, tone: "violet" },
  music: { icon: Music, tone: "rose" },
  download: { icon: Download, tone: "teal" },
  lan: { icon: Network, tone: "green" },
  cloudflare: { icon: Cloud, tone: "amber" },
  china: { icon: MapPin, tone: "rose" },
  globalProxy: { icon: Route, tone: "brand" },
  extraRules: { icon: ListPlus, tone: "teal" },
};

function capabilityMeta(id: string): { icon: Component; tone: string } {
  return CAPABILITY_META[id] ?? { icon: Sparkles, tone: "brand" };
}

const entriesOpen = ref(false);
const groupsOpen = ref(false);
const entryQuery = ref("");
const entryLimit = ref(150);

watch(
  () => props.report,
  () => {
    entriesOpen.value = false;
    groupsOpen.value = false;
    entryQuery.value = "";
    entryLimit.value = 150;
  },
);

const filteredEntries = computed(() => {
  const entries = props.report.entries ?? [];
  const query = entryQuery.value.trim().toLowerCase();
  if (!query) return entries;
  return entries.filter((entry) =>
    [
      entry.target,
      entry.value,
      entry.ruleType,
      entry.sourceLabel,
      entry.kind,
      entry.role,
      ...(entry.tags ?? []),
    ]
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

function entryKindBadgeClass(kind: string): string {
  if (kind === "extra") return "ri-badge--violet";
  if (kind === "ruleset") return "ri-badge--brand";
  if (kind === "inline") return "ri-badge--teal";
  return "ri-badge--muted";
}

function entryTags(tags?: string[]): string[] {
  return (tags ?? []).map((tag) => capabilityLabel(tag));
}
</script>

<template>
  <article class="ri-report" aria-live="polite">
    <header class="ri-report-hero">
      <div class="ri-report-hero-inner">
        <div class="ri-report-hero-top">
          <span class="ri-report-icon" aria-hidden="true">
            <ClipboardCheck />
          </span>
          <div class="ri-report-copy">
            <span class="ri-report-eyebrow">{{ t("规则检验报告") }}</span>
            <h2 class="ri-report-title">{{ report.name || t("未命名规则") }}</h2>
            <p class="ri-report-meta">{{ formatLine }}</p>
          </div>
          <div class="ri-report-badges">
            <span class="ri-badge" :class="isInternal ? 'ri-badge--brand' : 'ri-badge--teal'">
              {{ isInternal ? t("托管规则") : t("静态规则") }}
            </span>
            <span class="ri-badge">{{ t("{count} 个启用规则项", { count: summary.enabledEntries }) }}</span>
            <span class="ri-badge">{{ t("{count} 个策略组", { count: summary.groupCount }) }}</span>
          </div>
        </div>

        <div class="ri-hero-conclusions">
          <div class="ri-conclusion">
            <span class="ri-conclusion-label">{{ t("分流模式") }}</span>
            <strong class="ri-conclusion-value">{{ chinaModeLabel }}</strong>
          </div>
          <div class="ri-conclusion">
            <span class="ri-conclusion-label">{{ t("默认兜底") }}</span>
            <strong class="ri-conclusion-value">
              {{ report.routing.finalTarget || t("未设置") }}
              <template v-if="report.routing.finalTarget">
                · {{ roleLabel(report.routing.finalRole) }}
              </template>
            </strong>
          </div>
        </div>
      </div>
    </header>

    <section class="ri-panel" aria-labelledby="ri-report-summary-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--brand" aria-hidden="true">
            <ClipboardCheck />
          </span>
          <div>
            <h3 id="ri-report-summary-title" class="ri-panel-title">{{ t("检验概览") }}</h3>
            <p class="ri-panel-desc">{{ analysisNote }}</p>
          </div>
        </div>
      </header>

      <div class="ri-metrics">
        <div class="ri-metric ri-tone--brand">
          <span class="ri-metric-icon" aria-hidden="true"><FileText /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("启用规则项") }}</span>
            <strong class="ri-metric-value">
              {{ summary.enabledEntries }} / {{ summary.totalEntries }}
            </strong>
          </div>
        </div>
        <div class="ri-metric ri-tone--teal">
          <span class="ri-metric-icon" aria-hidden="true"><BookOpenCheck /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("规则集引用") }}</span>
            <strong class="ri-metric-value">{{ summary.rulesetCount }}</strong>
          </div>
        </div>
        <div class="ri-metric ri-tone--amber">
          <span class="ri-metric-icon" aria-hidden="true"><Flag /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("默认兜底") }}</span>
            <strong class="ri-metric-value" :title="report.routing.finalTarget || t('未设置')">
              {{ report.routing.finalTarget || t("未设置") }}
            </strong>
            <span class="ri-metric-sub">{{ roleLabel(report.routing.finalRole) }}</span>
          </div>
        </div>
        <div class="ri-metric ri-tone--green">
          <span class="ri-metric-icon" aria-hidden="true"><ListPlus /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("动态追加规则") }}</span>
            <strong class="ri-metric-value">{{ summary.extraCount }}</strong>
          </div>
        </div>
      </div>

      <div class="ri-insight">
        <div v-if="summary.dynamicFeatures.length" class="ri-insight-row">
          <span class="ri-insight-label">{{ t("运行时动态能力") }}：</span>
          <span
            v-for="feature in summary.dynamicFeatures"
            :key="feature"
            class="ri-badge ri-badge--violet"
          >
            {{ dynamicFeatureLabel(feature) }}
          </span>
        </div>
        <p class="ri-insight-note">{{ dynamicFeatureNote }}</p>
        <p class="ri-final-line" :class="{ 'ri-final-line--warn': !report.routing.finalTarget }">
          {{ report.routing.finalTarget ? finalRuleSummary : t("未检测到 MATCH / FINAL 兜底规则") }}
        </p>
      </div>
    </section>

    <section class="ri-panel" aria-labelledby="ri-report-capabilities-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--brand" aria-hidden="true"><Sparkles /></span>
          <div>
            <h3 id="ri-report-capabilities-title" class="ri-panel-title">{{ t("功能画像") }}</h3>
            <p class="ri-panel-desc">{{ capabilitiesSummaryText }}</p>
          </div>
        </div>
      </header>

      <p v-if="!report.capabilities.length" class="ri-empty-note">
        {{ t("未识别到常见功能特征；可展开下方规则明细查看具体内容") }}
      </p>
      <div v-else class="ri-cap-grid">
        <article
          v-for="cap in report.capabilities"
          :key="cap.id"
          class="ri-cap-card"
          :class="'ri-tone--' + capabilityMeta(cap.id).tone"
        >
          <div class="ri-cap-head">
            <span class="ri-cap-icon" aria-hidden="true">
              <component :is="capabilityMeta(cap.id).icon" />
            </span>
            <h4 class="ri-cap-name">{{ capabilityLabel(cap.id) }}</h4>
            <span class="ri-cap-count">{{ t("{count} 项证据", { count: cap.count }) }}</span>
          </div>
          <div class="ri-chip-row">
            <span v-for="(ev, idx) in cap.evidence" :key="idx" class="ri-chip ri-chip--mono">
              {{ evidenceText(ev) }}
            </span>
            <span v-if="cap.count > cap.evidence.length" class="ri-chip">
              +{{ cap.count - cap.evidence.length }}
            </span>
          </div>
        </article>
      </div>
    </section>

    <section class="ri-panel" aria-labelledby="ri-report-routing-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--teal" aria-hidden="true"><Split /></span>
          <div>
            <h3 id="ri-report-routing-title" class="ri-panel-title">{{ t("分流策略分析") }}</h3>
            <p class="ri-panel-desc">{{ trafficSummary }}</p>
          </div>
        </div>
      </header>

      <div class="ri-analysis-grid">
        <div class="ri-analysis-card ri-tone--sky">
          <div class="ri-analysis-head">
            <h4 class="ri-analysis-title">{{ t("中国大陆分流") }}</h4>
            <span class="ri-badge" :class="chinaModeTone">{{ chinaModeLabel }}</span>
          </div>
          <p class="ri-analysis-lead">{{ chinaSummary }}</p>
          <div
            v-if="report.routing.chinaDirect.length || report.routing.chinaProxy.length"
            class="ri-evidence-groups"
          >
            <div v-if="report.routing.chinaDirect.length" class="ri-evidence-group">
              <span class="ri-evidence-label">{{ t("直连证据") }}：</span>
              <span
                v-for="(ev, idx) in report.routing.chinaDirect"
                :key="'direct-' + idx"
                class="ri-chip ri-chip--mono"
              >
                {{ evidenceText(ev) }}
              </span>
            </div>
            <div v-if="report.routing.chinaProxy.length" class="ri-evidence-group">
              <span class="ri-evidence-label">{{ t("代理证据") }}：</span>
              <span
                v-for="(ev, idx) in report.routing.chinaProxy"
                :key="'proxy-' + idx"
                class="ri-chip ri-chip--mono"
              >
                {{ evidenceText(ev) }}
              </span>
            </div>
          </div>
        </div>

        <div class="ri-analysis-card ri-tone--violet">
          <div class="ri-analysis-head">
            <h4 class="ri-analysis-title">{{ t("目标分组与流量分布") }}</h4>
            <span v-if="report.routing.targets.length" class="ri-badge">
              {{ t("{count} 个目标", { count: report.routing.targets.length }) }}
            </span>
          </div>
          <p class="ri-analysis-lead">{{ targetSummary }}</p>
          <div v-if="report.routing.targets.length" class="ri-chip-row">
            <span
              v-for="target in report.routing.targets"
              :key="target.target"
              class="ri-chip"
            >
              {{ target.target }} · {{ roleLabel(target.role) }} · {{ t("{count} 项", { count: target.count }) }}
              <template v-if="target.groupKind"> · {{ target.groupKind }}</template>
            </span>
          </div>
        </div>

        <div class="ri-analysis-card ri-analysis-card--wide ri-tone--teal">
          <div class="ri-analysis-head">
            <h4 class="ri-analysis-title">{{ t("地区分流") }}</h4>
            <span class="ri-badge">
              {{
                report.routing.regionSplits.length
                  ? t("{count} 个地区", { count: report.routing.regionSplits.length })
                  : t("未检测到")
              }}
            </span>
          </div>
          <p class="ri-analysis-lead">{{ regionSummary }}</p>
          <div v-if="report.routing.regionSplits.length" class="ri-region-grid">
            <div
              v-for="split in report.routing.regionSplits"
              :key="split.iso2"
              class="ri-region-card"
            >
              <div class="ri-region-head">
                <strong class="ri-region-name">
                  {{ split.flag }} {{ split.nameZh }}
                  <span class="ri-region-en">{{ split.nameEn }}</span>
                </strong>
                <span class="ri-badge" :class="regionKindTone(split.kind)">
                  {{ regionKindLabel(split.kind) }}
                </span>
              </div>
              <p class="ri-region-desc">{{ regionKindDescription(split) }}</p>
              <div v-if="split.targets.length" class="ri-region-meta">
                <span class="ri-meta-label">{{ t("目标") }}：</span>
                <span v-for="target in split.targets" :key="target" class="ri-chip">{{ target }}</span>
              </div>
              <div v-if="split.selectors.length" class="ri-region-meta">
                <span class="ri-meta-label">{{ t("选择器") }}：</span>
                <span v-for="selector in split.selectors" :key="selector" class="ri-chip">
                  {{ selector }}
                </span>
              </div>
              <div v-if="split.evidence.length" class="ri-chip-row">
                <span v-for="(ev, idx) in split.evidence" :key="idx" class="ri-chip ri-chip--mono">
                  {{ evidenceText(ev) }}
                </span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <section class="ri-panel ri-panel--entries" aria-labelledby="ri-report-entries-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--amber" aria-hidden="true"><FileText /></span>
          <div>
            <h3 id="ri-report-entries-title" class="ri-panel-title">{{ t("规则明细") }}</h3>
            <p class="ri-panel-desc">{{ entriesSummary }}</p>
          </div>
        </div>
        <div class="ri-panel-actions">
          <button
            type="button"
            class="ri-btn ri-btn--soft ri-btn--sm"
            :aria-expanded="entriesOpen"
            @click="entriesOpen = !entriesOpen"
          >
            <component :is="entriesOpen ? ChevronUp : ChevronDown" />
            {{ entriesOpen ? t("收起规则明细") : t("展开规则明细") }}
          </button>
        </div>
      </header>

      <UiCollapse :open="entriesOpen">
        <div class="ri-entry-toolbar">
          <div class="ri-search-box">
            <Search aria-hidden="true" />
            <input
              v-model="entryQuery"
              type="text"
              inputmode="search"
              class="ri-search-input"
              :aria-label="t('搜索规则明细')"
              :placeholder="t('按目标分组、规则内容或类型筛选')"
              autocomplete="off"
              spellcheck="false"
            />
          </div>
          <span class="ri-entry-count">
            {{ t("显示 {shown} / {total} 条", { shown: visibleEntries.length, total: filteredEntries.length }) }}
          </span>
          <span v-if="report.summary.entriesTruncated" class="ri-entry-count">
            {{ t("规则内容较大，仅返回前 {max} 条明细", { max: 400 }) }}
          </span>
        </div>

        <p v-if="!visibleEntries.length" class="ri-empty-note">{{ t("没有匹配的规则明细") }}</p>
        <div v-else class="ri-entry-list">
          <div v-for="entry in visibleEntries" :key="entry.id" class="ri-entry-item" :data-role="entry.role">
            <div class="ri-entry-head">
              <span class="ri-badge" :class="entryKindBadgeClass(entry.kind)">
                {{ entryKindDesc(entry.kind) }}
              </span>
              <span class="ri-chip">{{ t("目标") }}: {{ entry.target || t("无") }}</span>
              <span class="ri-chip">{{ roleLabel(entry.role) }}</span>
              <span v-if="!entry.enabled" class="ri-badge ri-badge--muted">
                {{ t("已停用") }}
              </span>
              <span v-for="tag in entryTags(entry.tags)" :key="tag" class="ri-chip">{{ tag }}</span>
            </div>
            <p class="ri-entry-value">{{ entry.value }}</p>
          </div>
        </div>
        <div v-if="visibleEntries.length < filteredEntries.length" class="ri-more-wrap">
          <button type="button" class="ri-btn ri-btn--soft" @click="entryLimit += 150">
            {{ t("显示更多") }}
          </button>
        </div>
      </UiCollapse>
      <p v-if="!entriesOpen" class="ri-empty-note">
        {{ t("展开后可查看逐条规则、目标分组、角色与功能标签") }}
      </p>
    </section>

    <section
      v-if="report.groups.length"
      class="ri-panel ri-panel--groups"
      aria-labelledby="ri-report-groups-title"
    >
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--green" aria-hidden="true"><Network /></span>
          <div>
            <h3 id="ri-report-groups-title" class="ri-panel-title">{{ t("策略组") }}</h3>
            <p class="ri-panel-desc">{{ groupsSummary }}</p>
          </div>
        </div>
        <div class="ri-panel-actions">
          <button
            type="button"
            class="ri-btn ri-btn--soft ri-btn--sm"
            :aria-expanded="groupsOpen"
            @click="groupsOpen = !groupsOpen"
          >
            <component :is="groupsOpen ? ChevronUp : ChevronDown" />
            {{ groupsOpen ? t("收起策略组") : t("查看策略组") }}
          </button>
        </div>
      </header>

      <UiCollapse :open="groupsOpen">
        <div class="ri-group-grid">
          <div v-for="group in report.groups" :key="group.name" class="ri-group-card">
            <div class="ri-group-head">
              <strong class="ri-group-name">{{ group.name }}</strong>
              <span class="ri-badge ri-badge--muted">{{ group.kind }}</span>
              <span class="ri-badge">{{ roleLabel(group.role) }}</span>
            </div>
            <div v-if="group.members.length" class="ri-group-members">
              <span
                v-for="(member, idx) in group.members.slice(0, 6)"
                :key="idx"
                class="ri-chip ri-chip--mono"
              >
                {{ groupMemberLabel(member) }}
              </span>
              <span v-if="group.members.length > 6" class="ri-chip">
                +{{ group.members.length - 6 }}
              </span>
            </div>
          </div>
        </div>
      </UiCollapse>
      <p v-if="!groupsOpen" class="ri-empty-note">
        {{ t("展开后可查看策略组成员、类型与角色") }}
      </p>
    </section>
  </article>
</template>
