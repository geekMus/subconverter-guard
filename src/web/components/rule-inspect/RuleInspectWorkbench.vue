<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleInspectTarget, RuleInspection } from "@shared/types";
import {
  CircleAlert,
  FileText,
  Link2,
  RefreshCw,
  ScanSearch,
  Search,
  Sparkles,
  Split,
  Upload,
  X,
} from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { ruleStatusLabel } from "../../ruleCenterUi";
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
}>();

const targets = ref<RuleInspectTarget[]>([]);
const loadingTargets = ref(true);
const targetsLoaded = ref(false);
const targetsError = ref("");
const targetQuery = ref("");
const selectedTargetKey = ref("");
const publicQuery = ref("");
const inspecting = ref(false);
const analysisError = ref("");
const report = ref<RuleInspection | null>(null);
const reportOpen = ref(false);

const externalName = ref("");
const externalUrl = ref("");
const externalContent = ref("");
const externalError = ref("");
const externalFileName = ref("");
const fileInput = ref<HTMLInputElement | null>(null);

const filteredTargets = computed(() => {
  const query = targetQuery.value.trim().toLowerCase();
  if (!query) return targets.value;
  return targets.value.filter((target) =>
    [target.label, target.group, target.detail, target.status, target.url ?? ""]
      .join(" ")
      .toLowerCase()
      .includes(query),
  );
});

const selectedTarget = computed(
  () => targets.value.find((target) => target.key === selectedTargetKey.value) ?? null,
);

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
    if (!selectedTargetKey.value && targets.value.length && props.variant === "admin") {
      selectedTargetKey.value = targets.value[0]?.key ?? "";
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

function selectTarget(target: RuleInspectTarget) {
  selectedTargetKey.value = target.key;
  analysisError.value = "";
}

async function analyzeSelected() {
  const target = selectedTarget.value;
  if (!target) return;
  if (target.kind === "rule" && target.ruleId) {
    await runInspection({ ruleId: target.ruleId });
    return;
  }
  if (target.url) {
    await runInspection({ url: target.url, name: target.label || undefined });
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

const publicCustomSource = computed(() => {
  const value = selectedTargetKey.value.trim();
  if (!value) return "";
  return targets.value.some((target) => target.key === value) ? "" : value;
});

function onPublicSelectInput(event: Event) {
  const target = event.target;
  if (target instanceof HTMLInputElement && target.classList.contains("el-select__input")) {
    publicQuery.value = target.value;
  }
}

function onPublicSourceChange() {
  publicQuery.value = "";
  analysisError.value = "";
  externalError.value = "";
  if (props.variant === "public") {
    externalContent.value = "";
    externalFileName.value = "";
  }
}

async function analyzePublicSource() {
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
  const raw = selectedTargetKey.value.trim() || publicQuery.value.trim();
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

async function analyzeExternalUrl() {
  if (inspecting.value) return;
  const url = externalUrl.value.trim();
  if (!url) {
    externalError.value = t("请填写规则地址");
    return;
  }
  externalError.value = "";
  await runInspection({ url, name: externalName.value.trim() || undefined });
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
    externalError.value = t("外部规则内容不能超过 1 MB");
    return;
  }
  try {
    externalContent.value = await file.text();
    externalFileName.value = file.name;
    if (!externalName.value.trim()) externalName.value = file.name;
    externalError.value = "";
    if (props.variant === "public") {
      selectedTargetKey.value = "";
      publicQuery.value = "";
      await runInspection({ content: externalContent.value, name: file.name });
    }
  } catch (err) {
    externalError.value = t("读取文件失败：{reason}", {
      reason: err instanceof Error ? err.message : t("未知错误"),
    });
  }
}

function clearExternal() {
  externalContent.value = "";
  externalUrl.value = "";
  externalName.value = "";
  externalFileName.value = "";
  externalError.value = "";
}

async function applyFocus(id: string) {
  if (!id) return;
  if (!targetsLoaded.value) await loadTargets();
  if (!targets.value.some((target) => target.ruleId === id)) await loadTargets();
  const target = targets.value.find(
    (item) => item.kind === "rule" && item.ruleId === id,
  );
  if (target) {
    selectedTargetKey.value = target.key;
    await analyzeSelected();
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
            <h3 id="ri-pick-title">{{ variant === "public" ? t("选择规则来源") : t("选择规则") }}</h3>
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

      <div v-if="variant === 'public'" class="ri-public-workbench">
        <div class="ri-public-source">
          <div class="ri-public-source-head">
            <label class="ri-label" for="ri-public-source">{{ t("规则来源") }}</label>
          </div>
          <div class="ri-public-source-row">
            <div class="ri-select-host">
              <el-select
                id="ri-public-source"
                v-model="selectedTargetKey"
                class="ri-select"
                fit-input-width
                filterable
                allow-create
                default-first-option
                clearable
                @input="onPublicSelectInput"
                :loading="loadingTargets && !targetsLoaded"
                :placeholder="t('选择规则配置，或输入规则地址')"
                :aria-label="t('规则来源')"
                :no-data-text="t('暂无可选的规则配置')"
                :no-match-text="t('没有匹配的规则配置')"
                popper-class="pub-select-popper pub-select-popper--remote ri-select-popper"
                @change="onPublicSourceChange"
              >
                <template #label="{ label }">
                  <span class="ri-select-selected">
                    <span class="ri-select-selected__label">{{ label }}</span>
                  </span>
                </template>
                <el-option
                  v-if="publicCustomSource"
                  :label="publicCustomSource"
                  :value="publicCustomSource"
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
                      <span v-if="target.status" class="pub-remote-tags">
                        <span class="pub-remote-tag">{{ ruleStatusLabel(target.status) }}</span>
                      </span>
                    </span>
                  </el-option>
                </el-option-group>
              </el-select>
            </div>
            <button
              type="button"
              class="ri-btn ri-btn--primary ri-public-start"
              :disabled="(!selectedTargetKey.trim() && !publicQuery.trim()) || inspecting"
              @click="analyzePublicSource"
            >
              <RefreshCw v-if="inspecting" class="ri-spin" aria-hidden="true" />
              <ScanSearch v-else aria-hidden="true" />
              {{ inspecting ? t("正在检验...") : t("开始检验") }}
            </button>
          </div>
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

        <div class="ri-public-upload">
          <div class="ri-public-upload-copy">
            <span class="ri-label">{{ t("规则文件") }}</span>
            <p class="ri-hint">
              {{ t("支持 Subconverter / ACL4SSR INI、Clash YAML 与逐行规则，内容上限 1 MB；选择后自动开始检验。") }}
            </p>
          </div>
          <div class="ri-file-row">
            <button type="button" class="ri-btn ri-btn--soft" :disabled="inspecting" @click="chooseExternalFile">
              <Upload aria-hidden="true" />
              {{ t("选择文件并检验") }}
            </button>
            <span v-if="externalFileName" class="ri-file-name">
              {{ t("已读取文件：{name}", { name: externalFileName }) }}
            </span>
          </div>
          <input
            ref="fileInput"
            type="file"
            accept=".ini,.conf,.yaml,.yml,.txt,.list"
            class="ri-sr-only"
            tabindex="-1"
            @change="onFileChange"
          />
          <p v-if="externalError" class="ri-field-error" role="alert">
            <CircleAlert aria-hidden="true" />
            <span>{{ externalError }}</span>
          </p>
        </div>
      </div>

      <div v-else class="ri-input-grid">
        <div class="ri-pane ri-source-pane">
          <div class="ri-search-box">
            <Search aria-hidden="true" />
            <input
              v-model="targetQuery"
              type="text"
              inputmode="search"
              class="ri-search-input"
              :aria-label="t('搜索规则')"
              :placeholder="t('搜索规则名称、分组或地址')"
              autocomplete="off"
              spellcheck="false"
            />
            <button
              v-if="targetQuery"
              type="button"
              class="ri-search-clear"
              :aria-label="t('清空')"
              :title="t('清空')"
              @click="targetQuery = ''"
            >
              <X />
            </button>
          </div>

          <div v-if="loadingTargets && !targetsLoaded" class="ri-target-state">
            <RefreshCw class="ri-spin" aria-hidden="true" />
            <span>{{ t("正在加载规则来源...") }}</span>
          </div>
          <div v-else-if="targetsError" class="ri-target-state ri-target-state--error">
            <CircleAlert aria-hidden="true" />
            <span>{{ t("加载规则失败：{error}", { error: targetsError }) }}</span>
            <button type="button" class="ri-btn ri-btn--soft ri-btn--sm" @click="loadTargets">
              <RefreshCw />{{ t("重新加载") }}
            </button>
          </div>
          <div
            v-else-if="!targets.length"
            class="ri-target-state"
          >
            <span>{{ t("暂无可检验的规则") }}</span>
            <button
              type="button"
              class="ri-btn ri-btn--soft ri-btn--sm"
              @click="emit('openRules')"
            >
              {{ t("前往规则管理创建规则") }}
            </button>
          </div>
          <div v-else-if="!filteredTargets.length" class="ri-target-state">
            <span>{{ t("没有匹配的规则") }}</span>
          </div>
          <ul v-else class="ri-target-list" :aria-label="t('已有规则')">
            <li v-for="target in filteredTargets" :key="target.key">
              <button
                type="button"
                class="ri-target"
                :class="{ 'is-selected': target.key === selectedTargetKey }"
                :aria-pressed="target.key === selectedTargetKey"
                @click="selectTarget(target)"
              >
                <span class="ri-target-indicator" aria-hidden="true">
                  <svg v-if="target.key === selectedTargetKey" viewBox="0 0 16 16" fill="none">
                    <path
                      d="M3.2 8.4 6.5 11.6 12.8 4.9"
                      stroke="currentColor"
                      stroke-width="2"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                    />
                  </svg>
                </span>
                <span class="ri-target-main">
                  <span class="ri-target-title">
                    <strong>{{ target.label }}</strong>
                    <span v-if="target.status" class="ri-target-status">
                      {{ ruleStatusLabel(target.status) }}
                    </span>
                  </span>
                  <span v-if="target.group" class="ri-target-group">{{ target.group }}</span>
                  <span v-if="target.detail" class="ri-target-detail" :title="target.detail">
                    {{ target.detail }}
                  </span>
                </span>
              </button>
            </li>
          </ul>

          <div class="ri-source-footer">
            <span class="ri-selected-hint">
              {{ selectedTarget ? selectedTarget.label : t("请选择要检验的规则") }}
            </span>
            <button
              type="button"
              class="ri-btn ri-btn--primary"
              :disabled="!selectedTarget || inspecting"
              @click="analyzeSelected"
            >
              <RefreshCw v-if="inspecting" class="ri-spin" aria-hidden="true" />
              <ScanSearch v-else aria-hidden="true" />
              {{ inspecting ? t("正在检验...") : t("检验所选规则") }}
            </button>
          </div>
        </div>

        <div class="ri-pane ri-external-pane">
          <div class="ri-pane-head">
            <h4 class="ri-pane-title">{{ t("规则地址或文件") }}</h4>
            <p class="ri-pane-desc">
              {{ t("填写规则地址，或导入规则文件 / 粘贴规则内容；支持 Subconverter / ACL4SSR INI、Clash YAML（含 rules 与 proxy-groups）以及逐行规则列表，内容上限 1 MB") }}
            </p>
          </div>

          <div class="ri-field-grid">
            <label class="ri-field">
              <span class="ri-label">{{ t("规则名称（可选）") }}</span>
              <input
                v-model="externalName"
                type="text"
                class="ri-input"
                :aria-label="t('规则名称（可选）')"
                :placeholder="t('例如：其他 Subgate 用户的规则')"
                maxlength="200"
                autocomplete="off"
              />
            </label>
            <div class="ri-field">
              <span class="ri-label">{{ t("规则文件") }}</span>
              <div class="ri-file-row">
                <button type="button" class="ri-btn ri-btn--soft" @click="chooseExternalFile">
                  <Upload aria-hidden="true" />
                  {{ t("导入规则文件") }}
                </button>
                <span v-if="externalFileName" class="ri-file-name">
                  {{ t("已读取文件：{name}", { name: externalFileName }) }}
                </span>
              </div>
              <input
                ref="fileInput"
                type="file"
                accept=".ini,.conf,.yaml,.yml,.txt,.list"
                class="ri-sr-only"
                tabindex="-1"
                @change="onFileChange"
              />
            </div>
          </div>

          <div class="ri-field">
            <label class="ri-label" for="ri-external-url">{{ t("规则地址") }}</label>
            <div class="ri-url-row">
              <input
                id="ri-external-url"
                v-model="externalUrl"
                type="text"
                inputmode="url"
                class="ri-input ri-mono"
                :aria-label="t('规则地址')"
                placeholder="https://example.com/rules.ini"
                autocomplete="off"
                spellcheck="false"
                @keydown.enter.prevent="analyzeExternalUrl"
              />
              <button
                type="button"
                class="ri-btn ri-btn--primary"
                :disabled="!externalUrl.trim() || inspecting"
                @click="analyzeExternalUrl"
              >
                <RefreshCw v-if="inspecting" class="ri-spin" aria-hidden="true" />
                <Link2 v-else aria-hidden="true" />
                {{ inspecting ? t("正在检验...") : t("检验地址") }}
              </button>
            </div>
            <p class="ri-hint">
              {{ t("由服务端安全拉取该地址的规则内容并分析（单次超时 8 秒，失败自动重试 1 次，内容上限 2 MB）") }}
            </p>
          </div>

          <div class="ri-field">
            <label class="ri-label" for="ri-external-content">{{ t("规则内容") }}</label>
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
                v-if="externalContent || externalUrl || externalFileName"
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
    />
  </div>
</template>
