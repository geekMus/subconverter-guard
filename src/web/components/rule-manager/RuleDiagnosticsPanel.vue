<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleIssue, RulePreview, RuleValidation } from "@shared/types";
import {
  CheckCircle2,
  CircleAlert,
  Copy,
  FileText,
  GitCompare,
  LocateFixed,
  RefreshCw,
  ScanSearch,
  ShieldCheck,
  TriangleAlert,
} from "lucide-vue-next";
import { computed, ref } from "vue";
import { ruleFieldLabel, ruleIssueText } from "../../ruleCenterUi";
import type { RuleDiffSummary } from "./ruleStudio";
import UiButton from "../ui/UiButton.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";

type DiagTab = "validate" | "diff" | "ini";

const props = withDefaults(
  defineProps<{
    validation: RuleValidation | null;
    validating?: boolean;
    validationError?: string;
    preview: RulePreview | null;
    previewLoading?: boolean;
    routeTesting?: boolean;
    routeTestInput: string;
    diff: RuleDiffSummary;
    ruleId?: string;
  }>(),
  {
    validating: false,
    validationError: "",
    previewLoading: false,
    routeTesting: false,
    ruleId: "",
  },
);

const emit = defineEmits<{
  "update:routeTestInput": [value: string];
  runRouteTest: [];
  runValidate: [];
  refreshPreview: [];
  locateIssue: [issue: RuleIssue];
  locateRuleValue: [ruleValue: string];
  copyIni: [];
}>();

const activeTab = ref<DiagTab>("validate");

const issues = computed(() => props.validation?.issues ?? []);
const errorCount = computed(() => issues.value.filter((i) => i.severity === "error").length);
const warningCount = computed(() => issues.value.filter((i) => i.severity === "warning").length);
const totalChanges = computed(
  () => props.diff.addedCount + props.diff.removedCount + props.diff.modifiedCount,
);

const routeKindLabel = computed(() => {
  const kind = props.preview?.routeTest?.kind;
  if (kind === "extra") return t("动态追加");
  if (kind === "final") return t("兜底规则");
  return t("内联规则");
});

function pickSample(sample: string) {
  emit("update:routeTestInput", sample);
  emit("runRouteTest");
}
</script>

<template>
  <aside class="sg-diag-panel" :aria-label="t('实时诊断与路由测试')">
    <div class="sg-diag-route">
      <div class="sg-diag-route-head">
        <span class="sg-diag-route-title">
          <ScanSearch class="h-3.5 w-3.5 text-brand shrink-0" />
          <span>{{ t("即时路由测试") }}</span>
        </span>
      </div>

      <div class="mt-2 flex gap-1.5">
        <el-input
          :model-value="routeTestInput"
          size="small"
          class="mono flex-1"
          :aria-label="t('测试域名或 IP')"
          :placeholder="t('输入域名或 IP')"
          @update:model-value="emit('update:routeTestInput', $event)"
          @keyup.enter="emit('runRouteTest')"
        />
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :loading="routeTesting"
          @click="emit('runRouteTest')"
        >
          {{ t("测试") }}
        </UiButton>
      </div>

      <div class="sg-diag-samples">
        <button
          v-for="sample in ['google.com', 'bilibili.com', 'openai.com']"
          :key="sample"
          type="button"
          class="sg-sample-chip"
          @click="pickSample(sample)"
        >
          {{ sample }}
        </button>
      </div>

      <div
        v-if="preview?.routeTest"
        class="sg-route-box mt-2"
        :class="{
          'is-ok': preview.routeTest.validInput && preview.routeTest.matched,
          'is-err': !preview.routeTest.validInput,
        }"
      >
        <p v-if="!preview.routeTest.validInput" class="text-xs text-danger">
          {{ t("输入不是有效的域名、IP 或 URL") }}
        </p>
        <template v-else-if="preview.routeTest.matched">
          <div class="flex items-start justify-between gap-2">
            <div class="min-w-0">
              <p class="text-xs font-medium text-ink break-all">
                {{ routeKindLabel }} → {{ preview.routeTest.target }}
              </p>
              <p class="mono text-[11px] text-ink-3 break-all mt-0.5">
                {{ preview.routeTest.rule }}
              </p>
            </div>
            <button
              v-if="preview.routeTest.rule"
              type="button"
              class="sg-locate-btn shrink-0"
              :title="t('在列表中定位')"
              @click="emit('locateRuleValue', preview.routeTest.rule)"
            >
              <LocateFixed class="h-3.5 w-3.5" />
            </button>
          </div>
        </template>
        <p v-else class="text-xs text-ink-3">
          {{ t("未匹配到可离线验证的内联规则或动态追加规则") }}
        </p>
      </div>
    </div>

    <div class="sg-diag-tabs" role="tablist">
      <button
        type="button"
        role="tab"
        class="sg-diag-tab"
        :class="{ 'is-active': activeTab === 'validate' }"
        :aria-selected="activeTab === 'validate'"
        @click="activeTab = 'validate'"
      >
        <ShieldCheck class="h-3.5 w-3.5" />
        {{ t("校验") }}
        <span
          v-if="errorCount || warningCount"
          class="sg-diag-badge"
          :class="errorCount ? 'is-err' : 'is-warn'"
        >
          {{ errorCount || warningCount }}
        </span>
      </button>
      <button
        type="button"
        role="tab"
        class="sg-diag-tab"
        :class="{ 'is-active': activeTab === 'diff' }"
        :aria-selected="activeTab === 'diff'"
        @click="activeTab = 'diff'"
      >
        <GitCompare class="h-3.5 w-3.5" />
        {{ t("变更") }}
        <span v-if="totalChanges" class="sg-diag-badge is-info">{{ totalChanges }}</span>
      </button>
      <button
        type="button"
        role="tab"
        class="sg-diag-tab"
        :class="{ 'is-active': activeTab === 'ini' }"
        :aria-selected="activeTab === 'ini'"
        @click="activeTab = 'ini'; emit('refreshPreview')"
      >
        <FileText class="h-3.5 w-3.5" />
        INI
      </button>
    </div>

    <UiScrollArea class="sg-diag-body">
      <template v-if="activeTab === 'validate'">
        <div class="flex items-center justify-between gap-2 mb-2">
          <div class="flex items-center gap-1.5 text-xs">
            <CheckCircle2 v-if="validation?.ok" class="h-4 w-4 text-emerald-500" />
            <CircleAlert v-else class="h-4 w-4 text-danger" />
            <span class="font-medium text-ink">
              {{
                validation
                  ? validation.ok
                    ? t("校验通过")
                    : t("{errors} 个错误 · {warnings} 个警告", { errors: errorCount, warnings: warningCount })
                  : t("等待校验")
              }}
            </span>
          </div>
          <button
            type="button"
            class="sg-locate-btn"
            :disabled="validating"
            :title="t('重新校验')"
            :aria-label="t('重新校验')"
            @click="emit('runValidate')"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': validating }" />
          </button>
        </div>
        <p v-if="validationError" class="st-field-error text-xs mb-2">{{ validationError }}</p>
        <p v-if="validation?.ok && !issues.length" class="text-xs text-ink-3 py-4 text-center">
          {{ t("没有发现需要处理的问题") }}
        </p>
        <ul v-else class="space-y-1.5">
          <li
            v-for="(issue, idx) in issues"
            :key="idx + issue.code"
            class="sg-issue-item"
            :class="'is-' + issue.severity"
            @click="emit('locateIssue', issue)"
          >
            <TriangleAlert v-if="issue.severity === 'warning'" class="h-3.5 w-3.5 shrink-0 mt-0.5" />
            <CircleAlert v-else class="h-3.5 w-3.5 shrink-0 mt-0.5" />
            <div class="min-w-0 flex-1">
              <p class="text-xs text-ink leading-snug">{{ ruleIssueText(issue) }}</p>
              <span v-if="issue.field" class="text-[10px] text-ink-3 mt-0.5 inline-block">
                {{ ruleFieldLabel(issue.field) }}
              </span>
            </div>
          </li>
        </ul>
      </template>

      <template v-else-if="activeTab === 'diff'">
        <p v-if="!diff.items.length" class="text-xs text-ink-3 py-6 text-center">
          {{ t("当前草稿与已保存版本一致") }}
        </p>
        <ul v-else class="space-y-1.5">
          <li v-for="(item, idx) in diff.items" :key="idx" class="sg-diff-item" :class="'is-' + item.kind">
            <span class="sg-diff-sign">{{ item.kind === "added" ? "+" : item.kind === "removed" ? "−" : "~" }}</span>
            <div class="min-w-0 flex-1">
              <p class="mono text-[11px] text-ink truncate" :title="item.label">{{ item.label }}</p>
              <p v-if="item.detail" class="text-[10px] text-ink-3 truncate">{{ item.detail }}</p>
            </div>
          </li>
        </ul>
      </template>

      <template v-else>
        <div class="flex items-center justify-between gap-2 mb-2">
          <span class="text-[11px] text-ink-3 truncate">
            /__sg/rules/{{ ruleId || "dyn-..." }}.ini
          </span>
          <div class="flex gap-1">
            <UiButton type="button" variant="quiet" size="sm" :loading="previewLoading" @click="emit('refreshPreview')">
              <RefreshCw class="h-3 w-3" />
            </UiButton>
            <UiButton type="button" variant="quiet" size="sm" @click="emit('copyIni')">
              <Copy class="h-3 w-3" />
              {{ t("复制") }}
            </UiButton>
          </div>
        </div>
        <div v-if="preview?.dynamicGroupsHint?.length" class="mb-2 flex flex-wrap gap-1">
          <span v-for="g in preview.dynamicGroupsHint" :key="g" class="st-rule-chip">{{ g }}</span>
        </div>
        <el-input
          type="textarea"
          :rows="14"
          readonly
          :model-value="preview?.renderedIni || ''"
          class="mono"
          :aria-label="t('动态渲染的 INI')"
        />
      </template>
    </UiScrollArea>
  </aside>
</template>

<style scoped>
.sg-diag-panel {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-diag-route {
  padding: 12px;
  border-bottom: 1px solid var(--st-line);
}

.sg-diag-route-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sg-diag-route-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
  white-space: nowrap;
}

.sg-diag-samples {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
  margin-top: 8px;
}

.sg-sample-chip {
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
  cursor: pointer;
}

.sg-sample-chip:hover {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
}

.sg-route-box {
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-route-box.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 40%, var(--st-line));
  background: var(--st-ok-soft);
}

.sg-route-box.is-err {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
}

.sg-locate-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  cursor: pointer;
}

.sg-locate-btn:hover:not(:disabled) {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
}

.sg-diag-tabs {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-diag-tab {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-height: 36px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 12px;
  cursor: pointer;
}

.sg-diag-tab.is-active {
  border-bottom-color: var(--st-brand);
  background: var(--st-bg);
  color: var(--st-ink);
  font-weight: 600;
}

.sg-diag-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 999px;
  font-size: 10px;
  font-weight: 600;
}

.sg-diag-badge.is-err {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-diag-badge.is-warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.sg-diag-badge.is-info {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.sg-diag-body {
  flex: 1 1 0%;
  min-height: 0;
  overflow-y: auto;
  padding: 12px;
}

.sg-issue-item {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease);
}

.sg-issue-item:hover {
  border-color: var(--st-brand-line);
}

.sg-issue-item.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 40%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-issue-item.is-warning {
  border-color: color-mix(in srgb, var(--st-warn) 40%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.sg-diff-item {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 7px 9px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-diff-item.is-added {
  border-color: color-mix(in srgb, var(--st-ok) 40%, var(--st-line));
}

.sg-diff-item.is-removed {
  border-color: color-mix(in srgb, var(--st-danger) 40%, var(--st-line));
}

.sg-diff-item.is-modified {
  border-color: color-mix(in srgb, var(--st-warn) 40%, var(--st-line));
}

.sg-diff-sign {
  font-family: var(--st-font-mono);
  font-size: 12px;
  font-weight: 700;
  width: 14px;
  text-align: center;
  flex-shrink: 0;
}

.sg-diff-item.is-added .sg-diff-sign {
  color: var(--st-ok);
}

.sg-diff-item.is-removed .sg-diff-sign {
  color: var(--st-danger);
}

.sg-diff-item.is-modified .sg-diff-sign {
  color: var(--st-warn);
}
</style>
