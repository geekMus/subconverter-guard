<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleIssue, RulePreview, RuleValidation } from "@shared/types";
import { ElAutocomplete } from "element-plus/es/components/autocomplete/index";
import "element-plus/es/components/autocomplete/style/css";
import {
  ArrowRight,
  Check,
  CheckCircle2,
  CircleAlert,
  Copy,
  FileCode2,
  FileText,
  GitCompare,
  LocateFixed,
  Maximize2,
  Minimize2,
  RefreshCw,
  RotateCcw,
  ScanSearch,
  ShieldCheck,
  TriangleAlert,
} from "lucide-vue-next";
import { computed, ref } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";
import { ruleFieldLabel, ruleIssueText } from "../../ruleCenterUi";
import type { RuleDiffItem, RuleDiffSummary } from "./ruleStudio";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";

type DiagTab = "validate" | "diff" | "ini";

interface IniDisplayLine {
  num: number;
  kind: "section" | "comment" | "kv" | "plain" | "empty";
  raw: string;
  key?: string;
  val?: string;
}

interface RoutePresetItem {
  value: string;
  desc: string;
}

const props = withDefaults(
  defineProps<{
    validation: RuleValidation | null;
    validating?: boolean;
    validationError?: string;
    preview: RulePreview | null;
    previewLoading?: boolean;
    iniCopied?: boolean;
    routeTesting?: boolean;
    routeTestInput: string;
    diff: RuleDiffSummary;
    ruleId?: string;
    disabled?: boolean;
  }>(),
  {
    validating: false,
    validationError: "",
    previewLoading: false,
    iniCopied: false,
    routeTesting: false,
    ruleId: "",
    disabled: false,
  },
);

const emit = defineEmits<{
  "update:routeTestInput": [value: string];
  runRouteTest: [];
  runValidate: [];
  refreshPreview: [];
  locateIssue: [issue: RuleIssue];
  locateRuleValue: [ruleValue: string];
  locateEntryId: [entryId: string];
  revertDiffItem: [item: RuleDiffItem];
  revertAllDiff: [];
  copyIni: [];
}>();

const activeTab = ref<DiagTab>("validate");

const routePresets = computed<RoutePresetItem[]>(() => [
  { value: "www.google.com", desc: t("海外搜索") },
  { value: "api.openai.com", desc: t("AI 服务") },
  { value: "www.bilibili.com", desc: t("国内影音") },
  { value: "github.com", desc: t("代码托管") },
  { value: "192.168.1.1", desc: t("局域网 IP") },
]);

function queryRouteSuggestions(queryString: string, cb: (items: RoutePresetItem[]) => void) {
  const q = queryString.trim().toLowerCase();
  if (!q) {
    cb(routePresets.value);
    return;
  }
  cb(
    routePresets.value.filter(
      (item) => item.value.toLowerCase().includes(q) || item.desc.toLowerCase().includes(q),
    ),
  );
}

function handlePresetSelect(item: Record<string, unknown>) {
  const val = typeof item.value === "string" ? item.value : "";
  if (!val) return;
  emit("update:routeTestInput", val);
  emit("runRouteTest");
}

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

const tabIndex = computed(() =>
  activeTab.value === "validate" ? 0 : activeTab.value === "diff" ? 1 : 2,
);

function switchTab(tab: DiagTab) {
  activeTab.value = tab;
  if (tab === "ini") emit("refreshPreview");
}

function handleDiffRowClick(item: RuleDiffItem) {
  if (item.revertTarget.type === "entry" && item.kind !== "removed") {
    emit("locateEntryId", item.revertTarget.entryId);
  }
}

const iniLines = computed<IniDisplayLine[]>(() => {
  const raw = props.preview?.renderedIni;
  if (!raw) return [];
  return raw.split(/\r?\n/).map((line, index) => {
    const trimmed = line.trim();
    const num = index + 1;
    if (!trimmed) return { num, kind: "empty", raw: "" };
    if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
      return { num, kind: "section", raw: line };
    }
    if (trimmed.startsWith(";") || trimmed.startsWith("#")) {
      return { num, kind: "comment", raw: line };
    }
    const eqIdx = line.indexOf("=");
    if (eqIdx > 0) {
      return {
        num,
        kind: "kv",
        raw: line,
        key: line.slice(0, eqIdx),
        val: line.slice(eqIdx + 1),
      };
    }
    return { num, kind: "plain", raw: line };
  });
});

const iniDialogOpen = ref(false);
const iniFullscreen = ref(false);
const iniDialogDescription = computed(() =>
  iniLines.value.length
    ? t("共 {count} 行，完整渲染结果", { count: iniLines.value.length })
    : t("正在生成预览..."),
);

function openIniDialog() {
  if (!iniLines.value.length) return;
  iniFullscreen.value = false;
  iniDialogOpen.value = true;
}
</script>

<template>
  <aside class="sg-diag-panel" :aria-label="t('实时诊断与路由测试')">
    <section class="sg-diag-route">
      <div class="sg-diag-route-head">
        <span class="sg-diag-route-title">
          <span class="sg-route-icon" aria-hidden="true">
            <ScanSearch class="h-3.5 w-3.5" />
          </span>
          <span>{{ t("即时路由测试") }}</span>
        </span>
      </div>

      <div class="sg-route-form">
        <ElAutocomplete
          :model-value="routeTestInput"
          :fetch-suggestions="queryRouteSuggestions"
          :trigger-on-focus="true"
          :offset="POPUP_OFFSET"
          clearable
          size="small"
          class="mono sg-route-input"
          popper-class="sg-route-suggest-popper"
          :aria-label="t('测试域名或 IP')"
          :placeholder="t('点击选择预设，或输入域名 / IP')"
          @update:model-value="(val: string | number) => emit('update:routeTestInput', String(val ?? ''))"
          @select="handlePresetSelect"
          @keyup.enter="emit('runRouteTest')"
        >
          <template #default="{ item }">
            <div class="sg-suggest-row">
              <span class="mono sg-suggest-val">{{ item.value }}</span>
              <span class="sg-suggest-desc">{{ item.desc }}</span>
            </div>
          </template>
        </ElAutocomplete>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          class="sg-route-submit"
          :disabled="!routeTestInput.trim()"
          :loading="routeTesting"
          @click="emit('runRouteTest')"
        >
          {{ t("测试") }}
        </UiButton>
      </div>

      <Transition name="sg-route-reveal">
        <div
          v-if="preview?.routeTest"
          :key="(preview.routeTest.rule ?? '') + '|' + (preview.routeTest.target ?? '') + '|' + String(preview.routeTest.validInput)"
          class="sg-route-result"
          :class="{
            'is-ok': preview.routeTest.validInput && preview.routeTest.matched,
            'is-err': !preview.routeTest.validInput,
            'is-miss': preview.routeTest.validInput && !preview.routeTest.matched,
          }"
        >
          <p v-if="!preview.routeTest.validInput" class="sg-route-err-text">
            <CircleAlert class="h-3.5 w-3.5 shrink-0" />
            <span>{{ t("输入不是有效的域名、IP 或 URL") }}</span>
          </p>
          <template v-else-if="preview.routeTest.matched">
            <div class="sg-route-hit-top">
              <span class="sg-route-kind-pill">{{ routeKindLabel }}</span>
              <ArrowRight class="h-3 w-3 shrink-0 text-ink-3" aria-hidden="true" />
              <span class="sg-route-target-name" :title="preview.routeTest.target ?? ''">
                {{ preview.routeTest.target }}
              </span>
              <button
                v-if="preview.routeTest.rule"
                type="button"
                class="sg-locate-btn"
                :title="t('在列表中定位')"
                :aria-label="t('在列表中定位')"
                @click="emit('locateRuleValue', preview.routeTest.rule)"
              >
                <LocateFixed class="h-3.5 w-3.5" />
                <span>{{ t("定位") }}</span>
              </button>
            </div>
            <p class="mono sg-route-rule-line" :title="preview.routeTest.rule ?? ''">
              {{ preview.routeTest.rule }}
            </p>
          </template>
          <p v-else class="sg-route-miss-text">
            {{ t("未匹配到可离线验证的内联规则或动态追加规则") }}
          </p>
          <p
            v-if="preview.routeTest.validInput && preview.routeTest.skippedRulesets > 0"
            class="sg-route-skip-note"
          >
            {{ t("另有 {count} 条外部规则集由客户端解析", { count: preview.routeTest.skippedRulesets }) }}
          </p>
        </div>
      </Transition>
    </section>

    <div class="sg-diag-tabs" role="tablist">
      <span
        class="sg-diag-tab-indicator"
        :style="{ transform: `translateX(${tabIndex * 100}%)` }"
        aria-hidden="true"
      />
      <button
        type="button"
        role="tab"
        class="sg-diag-tab"
        :class="{ 'is-active': activeTab === 'validate' }"
        :aria-selected="activeTab === 'validate'"
        @click="switchTab('validate')"
      >
        <ShieldCheck class="h-3.5 w-3.5 shrink-0" />
        <span>{{ t("校验") }}</span>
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
        @click="switchTab('diff')"
      >
        <GitCompare class="h-3.5 w-3.5 shrink-0" />
        <span>{{ t("变更") }}</span>
        <span v-if="totalChanges" class="sg-diag-badge is-info">{{ totalChanges }}</span>
      </button>
      <button
        type="button"
        role="tab"
        class="sg-diag-tab"
        :class="{ 'is-active': activeTab === 'ini' }"
        :aria-selected="activeTab === 'ini'"
        @click="switchTab('ini')"
      >
        <FileText class="h-3.5 w-3.5 shrink-0" />
        <span>INI</span>
      </button>
    </div>

    <UiScrollArea class="sg-diag-body">
      <div v-if="activeTab === 'validate'" class="sg-diag-pane">
          <div
            class="sg-val-banner"
            :class="{
              'is-ok': Boolean(validation?.ok),
              'is-err': Boolean(validation && !validation.ok),
            }"
          >
            <CheckCircle2 v-if="validation?.ok" class="h-4 w-4 shrink-0 sg-val-icon" />
            <CircleAlert v-else class="h-4 w-4 shrink-0 sg-val-icon" />
            <div class="min-w-0 flex-1">
              <p class="sg-val-title">
                {{
                  validating
                    ? t("正在校验...")
                    : validation
                      ? validation.ok
                        ? t("校验通过")
                        : t("{errors} 个错误 · {warnings} 个警告", { errors: errorCount, warnings: warningCount })
                      : t("等待校验")
                }}
              </p>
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
              <span>{{ t("重新校验") }}</span>
            </button>
          </div>

          <p v-if="validationError" class="st-field-error text-xs">{{ validationError }}</p>
          <div v-if="validation?.ok && !issues.length" class="sg-diag-empty">
            <span class="sg-diag-empty-icon is-ok" aria-hidden="true">
              <CheckCircle2 class="h-4 w-4" />
            </span>
            <p>{{ t("没有发现需要处理的问题") }}</p>
          </div>
          <ul v-else-if="issues.length" class="sg-issue-list">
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
                <p class="sg-issue-msg">{{ ruleIssueText(issue) }}</p>
                <span v-if="issue.field" class="sg-issue-field">
                  {{ ruleFieldLabel(issue.field) }}
                </span>
              </div>
              <ArrowRight class="h-3.5 w-3.5 shrink-0 sg-issue-go" aria-hidden="true" />
            </li>
          </ul>
        </div>

        <div v-else-if="activeTab === 'diff'" class="sg-diag-pane">
          <div v-if="!diff.items.length" class="sg-diag-empty">
            <span class="sg-diag-empty-icon" aria-hidden="true">
              <GitCompare class="h-4 w-4" />
            </span>
            <p>{{ t("当前草稿与已保存版本一致") }}</p>
          </div>
          <template v-else>
            <div class="sg-diff-bar">
              <div class="sg-diff-summary">
                <span v-if="diff.addedCount" class="sg-diff-pill is-added">+{{ diff.addedCount }}</span>
                <span v-if="diff.modifiedCount" class="sg-diff-pill is-modified">~{{ diff.modifiedCount }}</span>
                <span v-if="diff.removedCount" class="sg-diff-pill is-removed">−{{ diff.removedCount }}</span>
              </div>
              <button
                v-if="!disabled"
                type="button"
                class="sg-diff-revert-all"
                @click="emit('revertAllDiff')"
              >
                <RotateCcw class="h-3 w-3" />
                <span>{{ t("全部撤销") }}</span>
              </button>
            </div>
            <ul class="sg-diff-list">
              <li
                v-for="(item, idx) in diff.items"
                :key="idx + item.label"
                class="sg-diff-item"
                :class="[
                  'is-' + item.kind,
                  { 'is-locatable': item.revertTarget.type === 'entry' && item.kind !== 'removed' },
                ]"
                @click="handleDiffRowClick(item)"
              >
                <span class="sg-diff-sign">{{ item.kind === "added" ? "+" : item.kind === "removed" ? "−" : "~" }}</span>
                <div class="min-w-0 flex-1">
                  <p class="mono sg-diff-label" :title="item.label">{{ item.label }}</p>
                  <p v-if="item.detail" class="sg-diff-detail" :title="item.detail">{{ item.detail }}</p>
                </div>
                <button
                  v-if="!disabled"
                  type="button"
                  class="sg-diff-revert-btn"
                  :title="t('撤销此变更')"
                  :aria-label="t('撤销此变更')"
                  @click.stop="emit('revertDiffItem', item)"
                >
                  <RotateCcw class="h-3 w-3" />
                  <span>{{ t("撤销") }}</span>
                </button>
              </li>
            </ul>
          </template>
        </div>

        <div v-else class="sg-diag-pane">
          <div class="sg-ini-card">
            <div class="sg-ini-card-head">
              <div class="sg-ini-title">
                <FileCode2 class="h-3.5 w-3.5 shrink-0 text-brand-text" aria-hidden="true" />
                <span class="sg-ini-label">{{ t("规则预览") }}</span>
                <span v-if="iniLines.length" class="sg-ini-lines-badge">
                  {{ t("{count} 行", { count: iniLines.length }) }}
                </span>
              </div>
              <div class="sg-ini-head-actions">
                <button
                  type="button"
                  class="sg-ini-icon-btn"
                  :disabled="!iniLines.length"
                  :title="t('放大查看')"
                  :aria-label="t('放大查看')"
                  @click="openIniDialog"
                >
                  <Maximize2 class="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  class="sg-ini-icon-btn"
                  :disabled="previewLoading"
                  :title="t('刷新预览')"
                  :aria-label="t('刷新预览')"
                  @click="emit('refreshPreview')"
                >
                  <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': previewLoading }" />
                </button>
                <button
                  type="button"
                  class="sg-ini-icon-btn"
                  :class="{ 'is-copied': iniCopied }"
                  :disabled="!preview?.renderedIni"
                  :title="iniCopied ? t('已复制') : t('复制 INI')"
                  :aria-label="iniCopied ? t('已复制') : t('复制 INI')"
                  @click="emit('copyIni')"
                >
                  <Check v-if="iniCopied" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                </button>
              </div>
            </div>

            <div v-if="preview?.dynamicGroupsHint?.length" class="sg-ini-meta">
              <span class="sg-ini-meta-label">{{ t("动态地区") }}</span>
              <div class="sg-ini-chips">
                <span v-for="g in preview.dynamicGroupsHint" :key="g" class="st-rule-chip">{{ g }}</span>
              </div>
            </div>

            <div v-if="iniLines.length" class="sg-ini-viewer mono">
              <div
                v-for="line in iniLines"
                :key="line.num"
                class="sg-ini-line"
                :class="'is-' + line.kind"
              >
                <span class="sg-ini-gutter" aria-hidden="true">{{ line.num }}</span>
                <span class="sg-ini-text">
                  <template v-if="line.kind === 'kv'">
                    <span class="sg-ini-key">{{ line.key }}</span><span class="sg-ini-eq">=</span><span class="sg-ini-val">{{ line.val }}</span>
                  </template>
                  <template v-else>{{ line.raw || " " }}</template>
                </span>
              </div>
            </div>
            <div v-else class="sg-ini-loading">
              <RefreshCw v-if="previewLoading" class="h-3.5 w-3.5 animate-spin" />
              <span>{{ t("正在生成预览...") }}</span>
            </div>
          </div>
        </div>
    </UiScrollArea>
  </aside>

  <UiDialog
    :open="iniDialogOpen"
    size="xl"
    :fullscreen="iniFullscreen"
    :title="t('规则预览')"
    :description="iniDialogDescription"
    @update:open="iniDialogOpen = $event"
  >
    <template #icon>
      <FileCode2 class="h-4 w-4 text-brand-text" aria-hidden="true" />
    </template>
    <template #header-actions>
      <el-button
        class="sg-ini-expand-btn"
        :title="iniFullscreen ? t('还原窗口') : t('全屏查看')"
        :aria-label="iniFullscreen ? t('还原窗口') : t('全屏查看')"
        @click="iniFullscreen = !iniFullscreen"
      >
        <Minimize2 v-if="iniFullscreen" class="h-4 w-4" />
        <Maximize2 v-else class="h-4 w-4" />
      </el-button>
    </template>
    <div v-if="iniLines.length" class="sg-ini-viewer sg-ini-viewer--dialog mono">
      <div
        v-for="line in iniLines"
        :key="line.num"
        class="sg-ini-line"
        :class="'is-' + line.kind"
      >
        <span class="sg-ini-gutter" aria-hidden="true">{{ line.num }}</span>
        <span class="sg-ini-text">
          <template v-if="line.kind === 'kv'">
            <span class="sg-ini-key">{{ line.key }}</span><span class="sg-ini-eq">=</span><span class="sg-ini-val">{{ line.val }}</span>
          </template>
          <template v-else>{{ line.raw || " " }}</template>
        </span>
      </div>
    </div>
    <div v-else class="sg-ini-loading">
      <RefreshCw v-if="previewLoading" class="h-3.5 w-3.5 animate-spin" />
      <span>{{ t("正在生成预览...") }}</span>
    </div>
    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" @click="iniDialogOpen = false">
        {{ t("关闭") }}
      </UiButton>
      <UiButton type="button" variant="primary" size="sm" :disabled="!preview?.renderedIni" @click="emit('copyIni')">
        <Check v-if="iniCopied" class="h-3.5 w-3.5" />
        <Copy v-else class="h-3.5 w-3.5" />
        {{ iniCopied ? t("已复制") : t("复制 INI") }}
      </UiButton>
    </template>
  </UiDialog>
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
  flex: 0 0 auto;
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
  gap: 7px;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
  white-space: nowrap;
}

.sg-route-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border-radius: var(--st-r-md);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.sg-route-form {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 9px;
}

.sg-route-input {
  flex: 1 1 0%;
  min-width: 0;
}

.sg-route-submit {
  flex-shrink: 0;
}

.sg-route-result {
  margin-top: 9px;
  padding: 9px 10px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-route-result.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 36%, var(--st-line));
  background: var(--st-ok-soft);
}

.sg-route-result.is-err {
  border-color: color-mix(in srgb, var(--st-danger) 42%, var(--st-line));
  background: var(--st-danger-soft);
}

.sg-route-hit-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.sg-route-kind-pill {
  flex-shrink: 0;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--st-bg);
  border: 1px solid var(--st-line);
  color: var(--st-ink-2);
  font-size: 10.5px;
  font-weight: 600;
}

.sg-route-target-name {
  min-width: 0;
  flex: 1;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-route-rule-line {
  margin: 6px 0 0;
  padding: 4px 7px;
  border-radius: var(--st-r-sm);
  background: color-mix(in srgb, var(--st-bg) 70%, transparent);
  color: var(--st-ink-2);
  font-size: 11px;
  word-break: break-all;
  line-height: 1.45;
}

.sg-route-err-text {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  font-size: 12px;
  color: var(--st-danger);
}

.sg-route-miss-text {
  margin: 0;
  font-size: 12px;
  color: var(--st-ink-2);
}

.sg-route-skip-note {
  margin: 5px 0 0;
  font-size: 11px;
  color: var(--st-ink-3);
}

.sg-route-reveal-enter-active,
.sg-route-reveal-leave-active {
  transition: opacity var(--st-t) var(--st-ease), transform var(--st-t) var(--st-ease);
}

.sg-route-reveal-enter-from,
.sg-route-reveal-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}

.sg-locate-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  flex-shrink: 0;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-locate-btn:hover:not(:disabled) {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
}

.sg-locate-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

/* Segmented tabs with sliding active indicator */
.sg-diag-tabs {
  position: relative;
  flex: 0 0 auto;
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-diag-tab-indicator {
  position: absolute;
  left: 0;
  bottom: 0;
  z-index: 2;
  width: calc(100% / 3);
  height: 2px;
  border-radius: 2px 2px 0 0;
  background: var(--st-brand);
  pointer-events: none;
  transition: transform var(--st-t) var(--st-ease);
}

@media (prefers-reduced-motion: reduce) {
  .sg-diag-tab-indicator {
    transition: none;
  }
}

.sg-diag-tab {
  position: relative;
  z-index: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-height: 38px;
  border: 0;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
  transition: color var(--st-t-fast) var(--st-ease), background var(--st-t-fast) var(--st-ease);
}

.sg-diag-tab:hover {
  color: var(--st-ink);
}

.sg-diag-tab.is-active {
  background: var(--st-bg);
  color: var(--st-ink);
  font-weight: 600;
}

.sg-diag-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 17px;
  height: 17px;
  padding: 0 5px;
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

.sg-diag-pane {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sg-val-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-val-banner.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 32%, var(--st-line));
  background: var(--st-ok-soft);
}

.sg-val-banner.is-ok .sg-val-icon {
  color: var(--st-ok);
}

.sg-val-banner.is-err {
  border-color: color-mix(in srgb, var(--st-danger) 36%, var(--st-line));
  background: var(--st-danger-soft);
}

.sg-val-banner.is-err .sg-val-icon {
  color: var(--st-danger);
}

.sg-val-title {
  margin: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-diag-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 26px 12px;
  border-radius: var(--st-r-lg);
  border: 1px dashed var(--st-line);
  background: var(--st-bg-soft);
  text-align: center;
  font-size: 12px;
  color: var(--st-ink-3);
}

.sg-diag-empty p {
  margin: 0;
}

.sg-diag-empty-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 30px;
  border-radius: 999px;
  background: var(--st-bg);
  border: 1px solid var(--st-line);
  color: var(--st-ink-3);
}

.sg-diag-empty-icon.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 32%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.sg-issue-list,
.sg-diff-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.sg-issue-item {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  border-left-width: 3px;
  background: var(--st-bg-soft);
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), transform var(--st-t-fast) var(--st-ease);
}

.sg-issue-item:hover {
  border-color: var(--st-brand-line);
  transform: translateX(1px);
}

.sg-issue-item.is-error {
  border-left-color: var(--st-danger);
  color: var(--st-danger);
}

.sg-issue-item.is-warning {
  border-left-color: var(--st-warn);
  color: var(--st-warn);
}

.sg-issue-msg {
  margin: 0;
  font-size: 12px;
  color: var(--st-ink);
  line-height: 1.45;
}

.sg-issue-field {
  display: inline-block;
  margin-top: 3px;
  font-size: 10.5px;
  color: var(--st-ink-3);
}

.sg-issue-go {
  margin-top: 2px;
  color: var(--st-ink-3);
  opacity: 0.65;
}

.sg-diff-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sg-diff-summary {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sg-diff-revert-all {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px 8px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease);
}

.sg-diff-revert-all:hover {
  border-color: color-mix(in srgb, var(--st-danger) 40%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-diff-pill {
  padding: 2px 8px;
  border-radius: 999px;
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 600;
}

.sg-diff-pill.is-added {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.sg-diff-pill.is-modified {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.sg-diff-pill.is-removed {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-diff-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 8px 7px 9px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  border-left-width: 3px;
  background: var(--st-bg-soft);
  transition: border-color var(--st-t-fast) var(--st-ease), background var(--st-t-fast) var(--st-ease);
}

.sg-diff-item.is-locatable {
  cursor: pointer;
}

.sg-diff-item.is-locatable:hover {
  border-color: var(--st-brand-line);
}

.sg-diff-item.is-added {
  border-left-color: var(--st-ok);
}

.sg-diff-item.is-removed {
  border-left-color: var(--st-danger);
}

.sg-diff-item.is-modified {
  border-left-color: var(--st-warn);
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

.sg-diff-label {
  margin: 0;
  font-size: 11.5px;
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-diff-detail {
  margin: 2px 0 0;
  font-size: 10.5px;
  color: var(--st-ink-3);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-diff-revert-btn {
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
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}

.sg-diff-revert-btn:hover {
  border-color: var(--st-brand-line);
  background: var(--st-bg);
  color: var(--st-brand-text);
}

.sg-ini-card {
  display: flex;
  flex-direction: column;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg);
  overflow: hidden;
}

.sg-ini-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 7px 10px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-ini-title {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  flex: 1 1 auto;
  overflow: hidden;
}

.sg-ini-label {
  min-width: 0;
  flex: 1 1 auto;
  overflow: hidden;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--st-ink);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-ini-lines-badge {
  flex-shrink: 0;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--st-bg);
  border: 1px solid var(--st-line);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 600;
}

.sg-ini-head-actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex: 0 0 auto;
}

.sg-ini-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-ini-icon-btn:hover:not(:disabled) {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
}

.sg-ini-icon-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.sg-ini-icon-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok, #22c55e) 50%, var(--st-line));
  color: var(--st-ok, #22c55e);
}

.sg-ini-meta {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 7px 10px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 55%, var(--st-bg));
}

.sg-ini-meta-label {
  flex-shrink: 0;
  padding-top: 2px;
  font-size: 10.5px;
  font-weight: 600;
  color: var(--st-ink-3);
}

.sg-ini-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  min-width: 0;
}

.sg-ini-viewer {
  overflow-x: auto;
  padding: 8px 0;
  background: var(--st-bg);
  font-size: 11px;
  line-height: 1.6;
}

.sg-ini-line {
  display: flex;
  align-items: baseline;
  min-width: max-content;
  padding-right: 12px;
}

.sg-ini-line:hover {
  background: color-mix(in srgb, var(--st-brand) 5%, transparent);
}

.sg-ini-line.is-section {
  margin-top: 4px;
  background: color-mix(in srgb, var(--st-brand) 7%, transparent);
}

.sg-ini-line.is-section:first-child {
  margin-top: 0;
}

.sg-ini-gutter {
  flex: none;
  width: 34px;
  padding: 0 8px 0 6px;
  margin-right: 10px;
  border-right: 1px solid var(--st-line);
  color: var(--st-ink-3);
  font-size: 10px;
  text-align: right;
  opacity: 0.7;
  user-select: none;
}

.sg-ini-text {
  white-space: pre;
  color: var(--st-ink-2);
}

.sg-ini-line.is-section .sg-ini-text {
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-ini-line.is-comment .sg-ini-text {
  color: var(--st-ink-3);
  font-style: italic;
}

.sg-ini-key {
  color: var(--st-violet);
  font-weight: 500;
}

.sg-ini-eq {
  color: var(--st-ink-3);
}

.sg-ini-val {
  color: var(--st-ink);
}

.sg-ini-viewer--dialog {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  font-size: 12px;
  line-height: 1.65;
}

.sg-ini-expand-btn.el-button {
  width: 34px;
  height: 34px;
  margin: 0;
  border: 1px solid transparent;
  border-radius: 9px;
  color: var(--st-ink-2);
}

.sg-ini-expand-btn.el-button:hover {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-brand-text);
}

.sg-ini-loading {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 28px 12px;
  font-size: 12px;
  color: var(--st-ink-3);
}

@media (max-width: 639px) {
  .sg-ini-icon-btn {
    width: 34px;
    height: 34px;
  }
}
</style>

<style>
.sg-route-suggest-popper.el-popper {
  border-color: var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.sg-route-suggest-popper .el-autocomplete-suggestion__list {
  padding: 4px;
}

.sg-route-suggest-popper .el-autocomplete-suggestion li {
  padding: 6px 10px;
  border-radius: 7px;
  line-height: 1.4;
}

.sg-route-suggest-popper .el-autocomplete-suggestion li:hover,
.sg-route-suggest-popper .el-autocomplete-suggestion li.highlighted {
  background: var(--st-bg-soft);
}

.sg-route-suggest-popper .sg-suggest-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  min-width: 0;
}

.sg-route-suggest-popper .sg-suggest-val {
  font-size: 12px;
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-route-suggest-popper .sg-suggest-desc {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--st-ink-3);
}
</style>
