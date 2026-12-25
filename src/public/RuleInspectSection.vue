<script setup lang="ts">
import { acceptLanguage, t } from "@shared/i18n";
import { tagStyle } from "@shared/remoteConfig";
import type { RuleInspectTarget, RuleInspection } from "@shared/types";
import {
  CircleAlert,
  ClipboardCheck,
  FileText,
  RefreshCw,
  ScanSearch,
  Sparkles,
  Split,
  Upload,
} from "lucide-vue-next";
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { POPUP_OFFSET } from "../web/popupOffset";
import RuleInspectReportDialog from "../web/components/rule-inspect/RuleInspectReportDialog.vue";
import "../web/components/rule-inspect/rule-inspect.css";

interface InspectRequest {
  ruleId?: string;
  url?: string;
  content?: string;
  name?: string;
}

interface PendingInspectSource {
  url: string;
  label?: string;
  token: number;
}

type PubSelectControl = {
  toggleMenu?: (event?: Event) => void;
  blur?: () => void;
};

const props = withDefaults(
  defineProps<{
    selectedKey?: string;
    lastReport?: RuleInspection | null;
    pendingSource?: PendingInspectSource | null;
  }>(),
  {
    selectedKey: "",
    lastReport: null,
    pendingSource: null,
  },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  "update:selectedKey": [value: string];
  "update:lastReport": [value: RuleInspection | null];
  pendingConsumed: [];
}>();

const targets = ref<RuleInspectTarget[]>([]);
const loadingTargets = ref(true);
const targetsLoaded = ref(false);
const targetsError = ref("");
const sourceQuery = ref("");
const inspecting = ref(false);
const analysisError = ref("");
const fileError = ref("");
const externalFileName = ref("");
const reportOpen = ref(false);
const isDragOver = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);
const sourceSelectRef = ref<PubSelectControl | null>(null);
const sourceMenuOpen = ref(false);
let sourcePointerStartedOnClear = false;
let sourcePointerIsTouch = false;

const selectedTargetKey = computed({
  get: () => props.selectedKey,
  set: (value: string | undefined | null) => {
    emit("update:selectedKey", value ?? "");
  },
});

const report = computed<RuleInspection | null>({
  get: () => props.lastReport,
  set: (value) => emit("update:lastReport", value),
});

const selectedTarget = computed(
  () => targets.value.find((target) => target.key === selectedTargetKey.value) ?? null,
);

const customSource = computed(() => {
  const value = selectedTargetKey.value.trim();
  if (!value) return "";
  return targets.value.some((target) => target.key === value) ? "" : value;
});

const groupedTargets = computed(() => {
  const groups: Array<{ label: string; targets: RuleInspectTarget[] }> = [];
  for (const target of targets.value) {
    const label = target.group.trim() || t("其他");
    let group = groups.find((item) => item.label === label);
    if (!group) {
      group = { label, targets: [] };
      groups.push(group);
    }
    group.targets.push(target);
  }
  return groups;
});

const matchedCapabilitiesCount = computed(() => {
  if (!report.value) return 0;
  return report.value.capabilities.filter((item) => item.count > 0).length;
});

function targetTagsForKey(key: string) {
  return targets.value.find((target) => target.key === key)?.tags ?? [];
}

function isClearIconClick(target: Element | null) {
  return Boolean(target?.closest(".el-select__clear"));
}

function clearTouchHoverState(host: EventTarget | null) {
  const root = host instanceof Element ? host.querySelector(".el-select") : null;
  root?.dispatchEvent(new MouseEvent("mouseleave"));
}

function sourceSelectAllowsInput(target: Element | null, isTouch: boolean) {
  const onInput = Boolean(target?.closest(".el-select__input"));
  return onInput && (!isTouch || sourceMenuOpen.value);
}

function handleSourceSelectPointerDown(event: PointerEvent) {
  const target = event.target as Element | null;
  sourcePointerIsTouch = event.pointerType === "touch";
  sourcePointerStartedOnClear = isClearIconClick(target);
  if (sourcePointerStartedOnClear) return;
  if (sourceSelectAllowsInput(target, sourcePointerIsTouch)) return;
  event.preventDefault();
}

function handleSourceSelectClick(event: MouseEvent) {
  const startedOnClear = sourcePointerStartedOnClear;
  const isTouch = sourcePointerIsTouch;
  sourcePointerStartedOnClear = false;
  if (startedOnClear) return;
  const target = event.target as Element | null;
  if (sourceSelectAllowsInput(target, isTouch)) return;
  event.preventDefault();
  event.stopPropagation();
  const wasOpen = sourceMenuOpen.value;
  sourceSelectRef.value?.toggleMenu?.(event);
  if (wasOpen) sourceSelectRef.value?.blur?.();
  if (isTouch) clearTouchHoverState(event.currentTarget);
}

function blurSourceSelect() {
  void nextTick(() => sourceSelectRef.value?.blur?.());
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Accept-Language": acceptLanguage(),
  };
  if (init?.body != null) headers["Content-Type"] = "application/json";
  const res = await fetch(path, { ...init, headers: { ...headers, ...(init?.headers ?? {}) } });
  if (!res.ok) {
    let message = t("请求失败（状态码 {status}）", { status: res.status });
    try {
      const data = (await res.json()) as { error?: string };
      if (data.error) message = data.error;
    } catch {
      // keep status fallback
    }
    throw new Error(message);
  }
  return (await res.json()) as T;
}

async function loadTargets() {
  loadingTargets.value = true;
  targetsError.value = "";
  try {
    const result = await request<{ targets?: RuleInspectTarget[] }>(
      "/api/public/rules/inspect/sources",
    );
    targets.value = Array.isArray(result.targets) ? result.targets : [];
    targetsLoaded.value = true;
    if (
      selectedTargetKey.value &&
      !isHttpRuleUrl(selectedTargetKey.value) &&
      !targets.value.some((target) => target.key === selectedTargetKey.value)
    ) {
      selectedTargetKey.value = "";
    }
  } catch (err) {
    targetsError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    loadingTargets.value = false;
  }
}

async function runInspection(payload: InspectRequest) {
  if (inspecting.value) return;
  inspecting.value = true;
  analysisError.value = "";
  try {
    const data = await request<RuleInspection>("/api/public/rules/inspect", {
      method: "POST",
      body: JSON.stringify(payload),
    });
    report.value = data;
    reportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    analysisError.value = message;
    emit("notify", t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    inspecting.value = false;
  }
}

function isHttpRuleUrl(value: string): boolean {
  try {
    const parsed = new URL(value);
    return ["http:", "https:"].includes(parsed.protocol) && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

function extractDynamicRuleId(url: string): string | null {
  try {
    const pathname = new URL(url, window.location.origin).pathname;
    const match = /\/__sg\/rules\/([^/?#]+)\.ini$/i.exec(pathname);
    return match?.[1] ?? null;
  } catch {
    return null;
  }
}

function onSourceSelectInput(event: Event) {
  const target = event.target;
  if (target instanceof HTMLInputElement && target.classList.contains("el-select__input")) {
    sourceQuery.value = target.value;
  }
}

function onSourceChange() {
  sourceQuery.value = "";
  analysisError.value = "";
  fileError.value = "";
  externalFileName.value = "";
  blurSourceSelect();
}

async function analyzeSource() {
  if (inspecting.value) return;
  const target = selectedTarget.value;
  if (target) {
    if (target.kind === "rule" && target.ruleId) {
      await runInspection({ ruleId: target.ruleId });
      return;
    }
    if (target.url) {
      await runInspection({ url: target.url, name: target.label || undefined });
    }
    return;
  }
  const raw = selectedTargetKey.value.trim() || sourceQuery.value.trim();
  if (!raw) {
    analysisError.value = t("请选择规则配置或输入规则地址");
    return;
  }
  if (!isHttpRuleUrl(raw)) {
    analysisError.value = t("请输入有效的 http(s) 规则地址");
    return;
  }
  await runInspection({ url: raw });
}

function chooseExternalFile() {
  fileInput.value?.click();
}

async function processFile(file: File) {
  if (file.size > 1_048_576) {
    fileError.value = t("外部规则内容不能超过 1 MB");
    return;
  }
  try {
    const content = await file.text();
    externalFileName.value = file.name;
    fileError.value = "";
    analysisError.value = "";
    selectedTargetKey.value = "";
    sourceQuery.value = "";
    await runInspection({ content, name: file.name });
  } catch (err) {
    fileError.value = t("读取文件失败：{reason}", {
      reason: err instanceof Error ? err.message : t("未知错误"),
    });
  }
}

async function onFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;
  await processFile(file);
}

function onDropzoneDragOver(event: DragEvent) {
  event.preventDefault();
  if (!inspecting.value) isDragOver.value = true;
}

function onDropzoneDragLeave() {
  isDragOver.value = false;
}

async function onDropzoneDrop(event: DragEvent) {
  event.preventDefault();
  isDragOver.value = false;
  if (inspecting.value) return;
  const file = event.dataTransfer?.files?.[0];
  if (!file) return;
  await processFile(file);
}

async function consumePendingSource(pending: PendingInspectSource | null) {
  if (!pending) return;
  emit("pendingConsumed");
  if (!targetsLoaded.value) await loadTargets();
  const rawUrl = pending.url.trim();
  const dynamicId = extractDynamicRuleId(rawUrl);
  const matched =
    (dynamicId
      ? targets.value.find((item) => item.kind === "rule" && item.ruleId === dynamicId)
      : null) ??
    targets.value.find((item) => item.url && item.url === rawUrl) ??
    (pending.label ? targets.value.find((item) => item.label === pending.label) : null);

  if (matched) {
    selectedTargetKey.value = matched.key;
    sourceQuery.value = "";
    if (matched.kind === "rule" && matched.ruleId) {
      await runInspection({ ruleId: matched.ruleId });
    } else if (matched.url) {
      await runInspection({ url: matched.url, name: matched.label || undefined });
    }
    return;
  }

  if (isHttpRuleUrl(rawUrl)) {
    selectedTargetKey.value = rawUrl;
    sourceQuery.value = "";
    await runInspection({ url: rawUrl, name: pending.label || undefined });
  }
}

watch(
  () => props.pendingSource?.token,
  () => {
    if (props.pendingSource) void consumePendingSource(props.pendingSource);
  },
);

onMounted(async () => {
  await loadTargets();
  if (props.pendingSource) {
    await consumePendingSource(props.pendingSource);
  }
});
</script>

<template>
  <div class="pub-inspect-view">
    <el-card shadow="never" class="pub-card pub-sheet">
      <header class="pub-sheet-head">
        <div class="pub-sheet-head__copy">
          <h1 class="pub-sheet-title">{{ t("规则策略检验") }}</h1>
          <p class="pub-sheet-desc">
            {{ t("选择公开页规则、输入外部规则地址或上传本地文件，查看分流策略与明细") }}
          </p>
        </div>
        <div v-if="report" class="pub-sheet-actions">
          <el-button
            native-type="button"
            class="pub-util-btn pub-util-btn--accent"
            :icon="ClipboardCheck"
            @click="reportOpen = true"
          >
            {{ t("查看最近报告") }}
          </el-button>
        </div>
      </header>

      <div class="pub-sheet-body">
        <div class="pub-field">
          <div class="pub-label-row">
            <label class="pub-label" for="pub-ri-source-select" @click.prevent>{{ t("规则来源") }}</label>
            <span v-if="targetsLoaded && targets.length" class="pub-label-hint">
              {{ t("{count} 个可选规则", { count: targets.length }) }}
            </span>
          </div>

          <div class="pub-inspect-source-row">
            <div
              class="pub-select-host"
              @click.capture="handleSourceSelectClick"
              @pointerdown.capture="handleSourceSelectPointerDown"
            >
              <el-select
                id="pub-ri-source-select"
                ref="sourceSelectRef"
                v-model="selectedTargetKey"
                class="pub-select"
                :class="{ 'is-open': sourceMenuOpen }"
                fit-input-width
                filterable
                allow-create
                clearable
                :loading="loadingTargets && !targetsLoaded"
                :placeholder="t('选择规则配置，或输入规则地址')"
                :aria-label="t('规则来源')"
                :no-data-text="t('暂无可选的规则配置')"
                :no-match-text="t('没有匹配的规则配置')"
                :offset="POPUP_OFFSET"
                popper-class="pub-select-popper pub-select-popper--remote"
                @input="onSourceSelectInput"
                @visible-change="sourceMenuOpen = $event"
                @change="onSourceChange"
              >
                <template #label="{ label, value }">
                  <span class="pub-remote-selected">
                    <span class="pub-remote-selected__label">{{ label }}</span>
                    <span v-if="targetTagsForKey(String(value ?? '')).length" class="pub-remote-tags">
                      <span
                        v-for="(tag, tagIndex) in targetTagsForKey(String(value ?? ''))"
                        :key="`${tagIndex}-${tag.text}`"
                        class="pub-remote-tag"
                        :style="tagStyle(tag.color)"
                      >
                        {{ tag.text }}
                      </span>
                    </span>
                  </span>
                </template>
                <el-option
                  v-if="customSource"
                  :label="customSource"
                  :value="customSource"
                />
                <el-option-group
                  v-for="group in groupedTargets"
                  :key="group.label"
                  :label="group.label"
                >
                  <el-option
                    v-for="target in group.targets"
                    :key="target.key"
                    :label="target.label"
                    :value="target.key"
                  >
                    <span class="pub-remote-option">
                      <span class="pub-remote-option__label">{{ target.label }}</span>
                      <span v-if="target.tags?.length" class="pub-remote-tags">
                        <span
                          v-for="(tag, tagIndex) in target.tags"
                          :key="`${tagIndex}-${tag.text}`"
                          class="pub-remote-tag"
                          :style="tagStyle(tag.color)"
                        >
                          {{ tag.text }}
                        </span>
                      </span>
                    </span>
                  </el-option>
                </el-option-group>
              </el-select>
            </div>

            <el-button
              type="primary"
              native-type="button"
              class="pub-main-btn pub-main-btn--primary pub-inspect-start"
              :loading="inspecting"
              :icon="inspecting ? undefined : ScanSearch"
              :disabled="(!selectedTargetKey.trim() && !sourceQuery.trim()) || inspecting"
              @click="analyzeSource"
            >
              {{ inspecting ? t("正在检验...") : t("开始检验") }}
            </el-button>
          </div>

          <p class="pub-field-desc">
            {{ t("支持直接输入 http(s) 规则地址；默认不会自动选中规则。") }}
          </p>

          <div v-if="loadingTargets && !targetsLoaded" class="pub-inline-state" role="status">
            <RefreshCw class="pub-spin" aria-hidden="true" />
            <span>{{ t("正在加载规则来源...") }}</span>
          </div>
          <div v-else-if="targetsError" class="pub-inline-state pub-inline-state--error" role="alert">
            <CircleAlert aria-hidden="true" />
            <span>{{ t("加载规则失败：{error}", { error: targetsError }) }}</span>
            <button type="button" class="pub-inline-action" @click="loadTargets">
              {{ t("重新加载") }}
            </button>
          </div>
          <p v-else-if="targetsLoaded && !targets.length" class="pub-field-desc">
            {{ t("暂无可选的规则配置，可直接输入规则地址。") }}
          </p>
        </div>

        <div class="pub-or-divider" aria-hidden="true">
          <span>{{ t("或上传本地文件") }}</span>
        </div>

        <div class="pub-field">
          <div
            class="pub-dropzone"
            :class="{ 'is-dragover': isDragOver, 'is-disabled': inspecting }"
            @dragover="onDropzoneDragOver"
            @dragleave="onDropzoneDragLeave"
            @drop="onDropzoneDrop"
          >
            <span class="pub-dropzone__icon" aria-hidden="true">
              <Upload />
            </span>
            <div class="pub-dropzone__copy">
              <strong class="pub-dropzone__title">
                {{ externalFileName ? t("已读取文件：{name}", { name: externalFileName }) : t("拖拽规则文件到此处，或点击选择") }}
              </strong>
              <p class="pub-dropzone__desc">
                {{ t("支持 Subconverter / ACL4SSR INI、Clash YAML 与逐行规则，上限 1 MB，选择后自动检验") }}
              </p>
            </div>
            <el-button
              native-type="button"
              class="pub-dropzone__btn"
              :icon="Upload"
              :disabled="inspecting"
              @click="chooseExternalFile"
            >
              {{ t("选择文件") }}
            </el-button>
            <input
              ref="fileInput"
              type="file"
              accept=".ini,.conf,.yaml,.yml,.txt,.list"
              class="pub-sr-only"
              tabindex="-1"
              @change="onFileChange"
            />
          </div>

          <el-text v-if="fileError" type="danger" size="small" class="pub-error" role="alert">
            {{ fileError }}
          </el-text>
        </div>

        <div v-if="analysisError" class="pub-inspect-error" role="alert">
          <CircleAlert aria-hidden="true" />
          <span>{{ t("规则检验失败：{error}", { error: analysisError }) }}</span>
        </div>
      </div>

      <footer class="pub-inspect-foot">
        <div v-if="report" class="pub-inspect-recent">
          <div class="pub-inspect-recent__main">
            <div class="pub-inspect-recent__head">
              <span class="pub-result-state is-ready">
                <span class="pub-result-state__dot" aria-hidden="true" />
                {{ report.summary.format.toUpperCase() }}
              </span>
              <strong class="pub-inspect-recent__name">{{ report.name }}</strong>
            </div>
            <p class="pub-inspect-recent__meta">
              <span>{{ t("{count} 条规则", { count: report.summary.totalEntries }) }}</span>
              <span aria-hidden="true">·</span>
              <span>{{ t("{count} 个策略组", { count: report.summary.groupCount }) }}</span>
              <span aria-hidden="true">·</span>
              <span>{{ t("覆盖 {matched}/{total} 项能力", { matched: matchedCapabilitiesCount, total: report.capabilities.length }) }}</span>
              <template v-if="report.summary.finalTarget">
                <span aria-hidden="true">·</span>
                <span>{{ t("兜底策略：") }}<code>{{ report.summary.finalTarget }}</code></span>
              </template>
            </p>
          </div>
          <el-button
            type="primary"
            native-type="button"
            class="pub-main-btn pub-main-btn--primary pub-inspect-reopen"
            :icon="ClipboardCheck"
            @click="reportOpen = true"
          >
            {{ t("查看完整报告") }}
          </el-button>
        </div>

        <ul v-else class="pub-inspect-pillars">
          <li>
            <span class="pub-inspect-pillar__icon" aria-hidden="true">
              <Sparkles />
            </span>
            <div class="pub-inspect-pillar__copy">
              <strong>{{ t("功能画像") }}</strong>
              <p>{{ t("识别 AI、流媒体与广告拦截覆盖") }}</p>
            </div>
          </li>
          <li>
            <span class="pub-inspect-pillar__icon" aria-hidden="true">
              <Split />
            </span>
            <div class="pub-inspect-pillar__copy">
              <strong>{{ t("分流策略分析") }}</strong>
              <p>{{ t("查看地区拆分、策略组与兜底去向") }}</p>
            </div>
          </li>
          <li>
            <span class="pub-inspect-pillar__icon" aria-hidden="true">
              <FileText />
            </span>
            <div class="pub-inspect-pillar__copy">
              <strong>{{ t("规则明细与结构") }}</strong>
              <p>{{ t("按类型、目标与关键词筛选完整条目") }}</p>
            </div>
          </li>
        </ul>
      </footer>
    </el-card>

    <RuleInspectReportDialog
      v-model:open="reportOpen"
      :report="report"
      variant="public"
    />
  </div>
</template>
