<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleInspectTarget, RuleInspection } from "@shared/types";
import {
  CircleAlert,
  FileText,
  RefreshCw,
  ScanSearch,
  Search,
  Sparkles,
  Split,
  Upload,
  X,
} from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { tagStyle } from "@shared/remoteConfig";
import { ruleStatusLabel } from "../../ruleCenterUi";
import { POPUP_OFFSET } from "../../popupOffset";
import type { RuleForkPayload } from "../rule-manager/ruleStudio";
import RuleInspectReportDialog from "./RuleInspectReportDialog.vue";
import "./rule-inspect.css";

interface InspectRequest {
  ruleId?: string;
  url?: string;
  content?: string;
  name?: string;
}

const props = withDefaults(
  defineProps<{
    loadSources: () => Promise<RuleInspectTarget[]>;
    inspect: (input: InspectRequest) => Promise<RuleInspection>;
    focusRuleId?: string;
    variant?: "admin" | "public";
  }>(),
  { focusRuleId: "", variant: "admin" },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openRules: [];
  forkRule: [payload: RuleForkPayload];
  focusConsumed: [];
}>();

const targets = ref<RuleInspectTarget[]>([]);
const loadingTargets = ref(true);
const targetsLoaded = ref(false);
const targetsError = ref("");
const selectedTargetKey = ref("");
const sourceQuery = ref("");
const inspecting = ref(false);
const analysisError = ref("");
const report = ref<RuleInspection | null>(null);
const reportOpen = ref(false);
const lastRequest = ref<InspectRequest | null>(null);

const externalName = ref("");
const externalContent = ref("");
const externalError = ref("");
const fileError = ref("");
const externalFileName = ref("");
const fileInput = ref<HTMLInputElement | null>(null);
const fieldLabelClass = computed(() => (props.variant === "public" ? "pub-label" : "st-label"));

const selectedTarget = computed(
  () => targets.value.find((target) => target.key === selectedTargetKey.value) ?? null,
);

function targetTagsForKey(key: string) {
  return targets.value.find((target) => target.key === key)?.tags ?? [];
}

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

async function loadTargets() {
  loadingTargets.value = true;
  targetsError.value = "";
  try {
    const list = await props.loadSources();
    targets.value = Array.isArray(list) ? list : [];
    targetsLoaded.value = true;
    if (
      selectedTargetKey.value &&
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

async function runInspection(request: InspectRequest) {
  if (inspecting.value) return;
  inspecting.value = true;
  analysisError.value = "";
  try {
    lastRequest.value = request;
    report.value = await props.inspect(request);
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

const customSource = computed(() => {
  const value = selectedTargetKey.value.trim();
  if (!value) return "";
  return targets.value.some((target) => target.key === value) ? "" : value;
});

function onSourceSelectInput(event: Event) {
  const target = event.target;
  if (target instanceof HTMLInputElement && target.classList.contains("el-select__input")) {
    sourceQuery.value = target.value;
  }
}

function onSourceChange() {
  sourceQuery.value = "";
  analysisError.value = "";
  externalError.value = "";
  fileError.value = "";
  externalContent.value = "";
  externalFileName.value = "";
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

async function analyzeExternalContent() {
  if (inspecting.value) return;
  const content = externalContent.value.trim();
  if (!content) {
    externalError.value = t("请粘贴或上传待检验的规则内容");
    return;
  }
  externalError.value = "";
  await runInspection({ content, name: externalName.value.trim() || undefined });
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
    fileError.value = t("外部规则内容不能超过 1 MB");
    return;
  }
  try {
    externalContent.value = await file.text();
    externalFileName.value = file.name;
    if (!externalName.value.trim()) externalName.value = file.name;
    fileError.value = "";
    externalError.value = "";
    selectedTargetKey.value = "";
    sourceQuery.value = "";
    await runInspection({ content: externalContent.value, name: file.name });
  } catch (err) {
    fileError.value = t("读取文件失败：{reason}", {
      reason: err instanceof Error ? err.message : t("未知错误"),
    });
  }
}

function clearExternal() {
  externalContent.value = "";
  externalName.value = "";
  externalFileName.value = "";
  externalError.value = "";
  fileError.value = "";
}

function handleForkFromReport() {
  const req = lastRequest.value;
  const rep = report.value;
  if (!rep || !req) return;
  reportOpen.value = false;
  if (req.ruleId) {
    emit("forkRule", { kind: "rule", ruleId: req.ruleId, name: rep.name || undefined });
  } else if (req.url) {
    emit("forkRule", { kind: "remote", url: req.url, name: req.name || rep.name || undefined });
  } else if (req.content) {
    emit("forkRule", { kind: "manual", content: req.content, name: req.name || rep.name || undefined });
  }
}

async function applyFocus(id: string) {
  if (!id) return;
  emit("focusConsumed");
  if (!targetsLoaded.value) await loadTargets();
  if (!targets.value.some((target) => target.ruleId === id)) await loadTargets();
  const target = targets.value.find(
    (item) => item.kind === "rule" && item.ruleId === id,
  );
  if (target) {
    selectedTargetKey.value = target.key;
    await analyzeSource();
  }
}

watch(
  () => props.focusRuleId,
  (id) => {
    if (id) void applyFocus(id);
  },
);

onMounted(async () => {
  await loadTargets();
  if (props.focusRuleId) {
    await applyFocus(props.focusRuleId);
  }
});
</script>

<template>
  <div class="ri-root" :class="'ri-root--' + variant">
    <header class="ri-hero">
      <div class="ri-hero-head">
        <span class="ri-hero-icon" aria-hidden="true"><ScanSearch /></span>
        <div class="ri-hero-copy">
          <h2 class="ri-title">{{ t("规则检验") }}</h2>
          <p class="ri-desc">
            {{
              variant === "public"
                ? t("选择公开页中的规则配置、输入规则地址，或上传规则文件，查看功能画像、分流策略与规则明细。")
                : t("选择要检验的规则，或填写外部规则地址、导入规则文件 / 粘贴内容，分析功能画像、分流策略与规则明细。")
            }}
          </p>
          <div class="ri-hero-points">
            <span class="ri-hero-point"><Sparkles aria-hidden="true" />{{ t("功能画像") }}</span>
            <span class="ri-hero-point"><Split aria-hidden="true" />{{ t("分流策略分析") }}</span>
            <span class="ri-hero-point"><FileText aria-hidden="true" />{{ t("规则明细与结构") }}</span>
          </div>
        </div>
      </div>
      <div v-if="$slots.actions" class="ri-hero-actions">
        <slot name="actions" />
      </div>
    </header>

    <section class="ri-card ri-input-card" aria-labelledby="ri-pick-title">
      <header class="ri-card-head">
        <div class="ri-card-heading">
          <span class="ri-section-icon ri-tone--brand" aria-hidden="true"><Search /></span>
          <div>
            <h3 id="ri-pick-title">{{ t("规则检验工具") }}</h3>
            <p>
              {{
                variant === "public"
                  ? t("选择公开页中的规则配置，或直接输入规则地址；上传规则文件后会自动检验。")
                  : t("可从规则库或规则配置中选择规则，也可以填写外部规则地址、导入规则文件或粘贴内容")
              }}
            </p>
          </div>
        </div>
        <span v-if="variant === 'admin' && targetsLoaded && targets.length" class="ri-count-pill">
          {{ t("{count} 个可选规则", { count: targets.length }) }}
        </span>
      </header>

      <div class="ri-source-form">
        <div class="ri-field ri-source-field">
          <label :class="fieldLabelClass" for="ri-source-select" @click.prevent>{{ t("规则来源") }}</label>
          <div class="ri-source-row">
            <div class="ri-select-host">
              <el-select
                id="ri-source-select"
                v-model="selectedTargetKey"
                class="ri-select"
                fit-input-width
                filterable
                allow-create
                clearable
                @input="onSourceSelectInput"
                :loading="loadingTargets && !targetsLoaded"
                :placeholder="t('选择规则配置，或输入规则地址')"
                :aria-label="t('规则来源')"
                :no-data-text="t('暂无可选的规则配置')"
                :no-match-text="t('没有匹配的规则配置')"
                :offset="POPUP_OFFSET"
                popper-class="pub-select-popper pub-select-popper--remote ri-select-popper"
                @change="onSourceChange"
              >
                <template #label="{ label, value }">
                  <span class="pub-remote-selected ri-select-selected">
                    <span class="pub-remote-selected__label ri-select-selected__label">{{ label }}</span>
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
                      <span v-if="target.tags?.length || target.status" class="pub-remote-tags">
                        <span
                          v-for="(tag, tagIndex) in target.tags ?? []"
                          :key="`${tagIndex}-${tag.text}`"
                          class="pub-remote-tag"
                          :style="tagStyle(tag.color)"
                        >
                          {{ tag.text }}
                        </span>
                        <span v-if="target.status && !target.tags?.length" class="pub-remote-tag">
                          {{ ruleStatusLabel(target.status) }}
                        </span>
                      </span>
                    </span>
                  </el-option>
                </el-option-group>
              </el-select>
            </div>
            <button
              type="button"
              class="ri-btn ri-btn--primary ri-source-start"
              :disabled="(!selectedTargetKey.trim() && !sourceQuery.trim()) || inspecting"
              @click="analyzeSource"
            >
              <RefreshCw v-if="inspecting" class="ri-spin" aria-hidden="true" />
              <ScanSearch v-else aria-hidden="true" />
              {{ inspecting ? t("正在检验...") : t("开始检验") }}
            </button>
          </div>
          <p class="ri-hint">
            {{ t("可直接输入 http(s) 规则地址；不会自动选中默认规则。") }}
          </p>
          <div v-if="loadingTargets && !targetsLoaded" class="ri-public-state" role="status">
            <RefreshCw class="ri-spin" aria-hidden="true" />
            <span>{{ t("正在加载规则来源...") }}</span>
          </div>
          <div v-else-if="targetsError" class="ri-public-state ri-public-state--error" role="alert">
            <CircleAlert aria-hidden="true" />
            <span>{{ t("加载规则失败：{error}", { error: targetsError }) }}</span>
            <button type="button" class="ri-btn ri-btn--soft ri-btn--sm" @click="loadTargets">
              {{ t("重新加载") }}
            </button>
          </div>
          <p v-else-if="targetsLoaded && !targets.length" class="ri-hint">
            {{ t("暂无可选的规则配置，可直接输入规则地址。") }}
          </p>
        </div>

        <div class="ri-field ri-upload-field">
          <span :class="fieldLabelClass">{{ t("规则文件") }}</span>
          <div class="ri-file-row">
            <button type="button" class="ri-btn ri-btn--soft" :disabled="inspecting" @click="chooseExternalFile">
              <Upload aria-hidden="true" />
              {{ t("选择文件并检验") }}
            </button>
            <span v-if="externalFileName" class="ri-file-name">
              {{ t("已读取文件：{name}", { name: externalFileName }) }}
            </span>
          </div>
          <p class="ri-hint">
            {{ t("支持 Subconverter / ACL4SSR INI、Clash YAML 与逐行规则，内容上限 1 MB；选择后自动开始检验。") }}
          </p>
          <input
            ref="fileInput"
            type="file"
            accept=".ini,.conf,.yaml,.yml,.txt,.list"
            class="ri-sr-only"
            tabindex="-1"
            @change="onFileChange"
          />
          <p v-if="fileError" class="ri-field-error" role="alert">
            <CircleAlert aria-hidden="true" />
            <span>{{ fileError }}</span>
          </p>
        </div>
      </div>

      <div v-if="variant === 'admin'" class="ri-pane ri-paste-pane">
        <div class="ri-pane-head">
          <h4 class="ri-pane-title">{{ t("或粘贴规则内容") }}</h4>
          <p class="ri-pane-desc">
            {{ t("支持 Subconverter / ACL4SSR INI、Clash YAML（含 rules 与 proxy-groups）以及逐行规则列表，内容上限 1 MB") }}
          </p>
        </div>
        <div class="ri-field">
          <label :class="fieldLabelClass" for="ri-external-name">{{ t("规则名称（可选）") }}</label>
          <input
            id="ri-external-name"
            v-model="externalName"
            type="text"
            class="ri-input"
            :aria-label="t('规则名称（可选）')"
            :placeholder="t('例如：其他 Subgate 用户的规则')"
            maxlength="200"
            autocomplete="off"
          />
        </div>
        <div class="ri-field">
          <label :class="fieldLabelClass" for="ri-external-content">{{ t("规则内容") }}</label>
          <textarea
            id="ri-external-content"
            v-model="externalContent"
            class="ri-input ri-textarea ri-mono"
            rows="6"
            :aria-label="t('外部规则内容')"
            :placeholder="t('粘贴 INI、Clash YAML 或逐行规则，例如 DOMAIN-SUFFIX,example.com,Proxy')"
            spellcheck="false"
          ></textarea>
          <p v-if="externalError" class="ri-field-error" role="alert">
            <CircleAlert aria-hidden="true" />
            <span>{{ externalError }}</span>
          </p>
          <div class="ri-content-actions">
            <button
              v-if="externalContent || externalFileName || externalName"
              type="button"
              class="ri-btn ri-btn--quiet"
              @click="clearExternal"
            >
              <X aria-hidden="true" />
              {{ t("清空") }}
            </button>
            <button
              type="button"
              class="ri-btn ri-btn--primary"
              :disabled="!externalContent.trim() || inspecting"
              @click="analyzeExternalContent"
            >
              <RefreshCw v-if="inspecting" class="ri-spin" aria-hidden="true" />
              <ScanSearch v-else aria-hidden="true" />
              {{ inspecting ? t("正在检验...") : t("检验内容") }}
            </button>
          </div>
        </div>
      </div>

      <div v-if="analysisError" class="ri-alert" role="alert">
        <CircleAlert aria-hidden="true" />
        <span>{{ t("规则检验失败：{error}", { error: analysisError }) }}</span>
      </div>
    </section>

    <RuleInspectReportDialog
      v-model:open="reportOpen"
      :report="report"
      :variant="variant"
      @fork="handleForkFromReport"
    />
  </div>
</template>
