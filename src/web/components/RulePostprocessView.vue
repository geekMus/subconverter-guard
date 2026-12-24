<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  buildRulePostprocessShareDocument,
  cloneRulePostprocessProfile,
  mergeRulePostprocessProfile,
  parseRulePostprocessShare,
} from "@shared/rulePostprocess";
import type { RulePostprocessShareErrorCode } from "@shared/rulePostprocess";
import type {
  RegionDiagnosticEntry,
  RegionPolicyReport,
  RulePostprocessProfile,
  RuntimeSettings,
} from "@shared/types";
import {
  Download,
  Globe2,
  Layers,
  ListFilter,
  MapPin,
  Plus,
  RefreshCw,
  RotateCcw,
  Share2,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatTime } from "../format";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
}>();

const BASE_SOURCE_OPTIONS = computed(() => [
  { value: "builtin", label: t("内置 Subgate 基座（推荐）") },
  { value: "upstream", label: t("自定义上游规则") },
]);

const BUILTIN_FETCH_MODE_OPTIONS = computed(() => [
  { value: "auto", label: t("自动（配置公开基址则自托管，否则镜像上游）") },
  { value: "self_hosted", label: t("自托管（Subgate 公开路由）") },
  { value: "mirror", label: t("镜像上游 ACL4SSR") },
]);

const CONFLICT_POLICY_OPTIONS = computed(() => [
  { value: "name_first", label: t("名称优先（推荐）") },
  { value: "geo_first", label: t("服务器归属地优先") },
]);

const TEMPLATE_TYPE_OPTIONS = computed(() => [
  { value: "url-test", label: t("自动测速（url-test）") },
  { value: "fallback", label: t("故障转移（fallback）") },
  { value: "load-balance", label: t("负载均衡（load-balance）") },
  { value: "select", label: t("手动选择（select）") },
]);

type SelectorListKey = "all" | "regions" | "append" | "keep" | "none";
const SELECTOR_KEYS: SelectorListKey[] = ["all", "regions", "append", "keep", "none"];

const {
  draft: form,
  dirty: settingsDirty,
  dirtyCount,
  commit: commitSettings,
  reset: resetSettings,
} = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);

const loadingSettings = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const fieldErrors = reactive<Record<string, string>>({});
const saveError = ref("");
const defaultsProfile = ref<RulePostprocessProfile>(
  cloneRulePostprocessProfile(DEFAULT_SETTINGS.rulePostprocess),
);

const regionPriorityText = ref("");
const selectorTexts = reactive<Record<SelectorListKey, string>>({
  all: "",
  regions: "",
  append: "",
  keep: "",
  none: "",
});
const extraRulesText = ref("");
interface PreferredRow {
  selector: string;
  regions: string;
}
const preferredRows = ref<PreferredRow[]>([]);

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

function parseRegionCodes(raw: string): string[] {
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

function parseLineList(raw: string): string[] {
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

function parsePreferredRows(): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const row of preferredRows.value) {
    const selector = row.selector.trim();
    if (!selector) continue;
    const codes = parseRegionCodes(row.regions);
    if (!codes.length) continue;
    out[selector] = codes;
  }
  return out;
}

function syncPriorityText() {
  regionPriorityText.value = (form.regionPriority ?? []).join(", ");
}

function syncSelectorTexts() {
  const selectors = form.rulePostprocess.regionSelectors;
  for (const key of SELECTOR_KEYS) {
    const list = selectors[key];
    selectorTexts[key] = Array.isArray(list) ? list.join("\n") : "";
  }
}

function syncPreferredRows() {
  const preferred = form.rulePostprocess.regionSelectors.preferred ?? {};
  preferredRows.value = Object.entries(preferred).map(([selector, codes]) => ({
    selector,
    regions: Array.isArray(codes) ? codes.join(", ") : "",
  }));
}

function syncExtraRulesText() {
  extraRulesText.value = (form.rulePostprocess.extraRules ?? []).join("\n");
}

function syncProfileTextFields() {
  syncSelectorTexts();
  syncPreferredRows();
  syncExtraRulesText();
}

function syncAllTextFields() {
  syncPriorityText();
  syncProfileTextFields();
}

function onPriorityInput(value: string) {
  regionPriorityText.value = value;
  form.regionPriority = parseRegionCodes(value);
  delete fieldErrors.regionPriority;
  saveError.value = "";
}

function updateSelectorText(key: SelectorListKey, value: string) {
  selectorTexts[key] = value;
  form.rulePostprocess.regionSelectors[key] = parseLineList(value);
  delete fieldErrors.selectors;
  saveError.value = "";
}

function onAllSelectorInput(value: string) {
  updateSelectorText("all", value);
}

function onRegionsSelectorInput(value: string) {
  updateSelectorText("regions", value);
}

function onAppendSelectorInput(value: string) {
  updateSelectorText("append", value);
}

function onKeepSelectorInput(value: string) {
  updateSelectorText("keep", value);
}

function onNoneSelectorInput(value: string) {
  updateSelectorText("none", value);
}

function updatePreferredRow(index: number, field: keyof PreferredRow, value: string) {
  const row = preferredRows.value[index];
  if (!row) return;
  row[field] = value;
  form.rulePostprocess.regionSelectors.preferred = parsePreferredRows();
  delete fieldErrors.preferred;
  saveError.value = "";
}

function addPreferredRow() {
  preferredRows.value.push({ selector: "", regions: "" });
}

function removePreferredRow(index: number) {
  preferredRows.value.splice(index, 1);
  form.rulePostprocess.regionSelectors.preferred = parsePreferredRows();
  delete fieldErrors.preferred;
  saveError.value = "";
}

function updateExtraRulesText(value: string) {
  extraRulesText.value = value;
  form.rulePostprocess.extraRules = parseLineList(value);
  delete fieldErrors.extraRules;
  saveError.value = "";
}

function addAlias() {
  form.rulePostprocess.regionAliases.push({ token: "", iso2: "" });
}

function removeAlias(index: number) {
  form.rulePostprocess.regionAliases.splice(index, 1);
  delete fieldErrors.aliases;
  saveError.value = "";
}

function updateAliasToken(index: number, value: string) {
  const alias = form.rulePostprocess.regionAliases[index];
  if (!alias) return;
  alias.token = value;
  delete fieldErrors.aliases;
  saveError.value = "";
}

function updateAliasIso2(index: number, value: string) {
  const alias = form.rulePostprocess.regionAliases[index];
  if (!alias) return;
  alias.iso2 = value.toUpperCase();
  delete fieldErrors.aliases;
  saveError.value = "";
}

const baseSourceValue = computed({
  get: () => form.rulePostprocess.baseSource,
  set: (value: string) => {
    form.rulePostprocess.baseSource = value;
    delete fieldErrors.baseSource;
    delete fieldErrors.upstreamUrl;
    saveError.value = "";
  },
});

const builtinFetchModeValue = computed({
  get: () => form.builtinFetchMode,
  set: (value: string) => {
    form.builtinFetchMode = value as RuntimeSettings["builtinFetchMode"];
  },
});

const regionConflictValue = computed({
  get: () => form.regionPolicyConflict,
  set: (value: string) => {
    form.regionPolicyConflict = value as RuntimeSettings["regionPolicyConflict"];
  },
});

const templateTypeValue = computed({
  get: () => form.rulePostprocess.regionGroupTemplate.type,
  set: (value: string) => {
    form.rulePostprocess.regionGroupTemplate.type = value;
    delete fieldErrors.template;
    saveError.value = "";
  },
});

const templateTimeout = computed<number | undefined>({
  get: () => {
    const value = form.rulePostprocess.regionGroupTemplate.timeout;
    return typeof value === "number" && value > 0 ? value : undefined;
  },
  set: (value) => {
    form.rulePostprocess.regionGroupTemplate.timeout =
      typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
  },
});

const extraRuleCount = computed(() => parseLineList(extraRulesText.value).length);

watch(
  () => [
    form.rulePostprocess.regionNamingFormat,
    form.rulePostprocess.regionFallbackName,
    form.rulePostprocess.regionGroupTemplate.type,
    form.rulePostprocess.regionGroupTemplate.url,
    form.rulePostprocess.regionGroupTemplate.interval,
    form.rulePostprocess.regionGroupTemplate.timeout,
    form.rulePostprocess.regionGroupTemplate.tolerance,
  ],
  () => {
    delete fieldErrors.namingFormat;
    delete fieldErrors.fallbackName;
    delete fieldErrors.template;
    saveError.value = "";
  },
);

watch(
  () => [form.publicBaseUrl, form.regionPolicyConflict, form.builtinFetchMode],
  () => {
    delete fieldErrors.publicBaseUrl;
    delete fieldErrors.regionPolicyConflict;
    delete fieldErrors.builtinFetchMode;
    saveError.value = "";
  },
);

watch(
  () => form.rulePostprocess.upstreamUrl,
  () => {
    delete fieldErrors.upstreamUrl;
    saveError.value = "";
  },
);

watch(
  () => form.rulePostprocess.baseSource,
  () => {
    delete fieldErrors.baseSource;
    saveError.value = "";
  },
);

const diagnosticsOpen = ref(false);
const diagnosticsLoading = ref(false);
const diagnosticsError = ref("");
const diagnosticsEntries = ref<RegionDiagnosticEntry[]>([]);

async function loadDiagnostics() {
  diagnosticsLoading.value = true;
  diagnosticsError.value = "";
  try {
    const result = await api.regionDiagnostics();
    diagnosticsEntries.value = Array.isArray(result.entries) ? result.entries : [];
  } catch (err) {
    diagnosticsError.value = err instanceof Error ? err.message : t("未知错误");
  } finally {
    diagnosticsLoading.value = false;
  }
}

function openDiagnostics() {
  diagnosticsOpen.value = true;
  void loadDiagnostics();
}

function countryEntries(report: RegionPolicyReport): Array<{ code: string; count: number }> {
  return Object.entries(report.countryCounts ?? {})
    .map(([code, count]) => ({ code, count: Number(count) }))
    .sort((left, right) => right.count - left.count || left.code.localeCompare(right.code));
}

function countryFlag(code: string): string {
  return [...code.toUpperCase()]
    .map((ch) => String.fromCodePoint(0x1f1e6 + ch.charCodeAt(0) - 65))
    .join("");
}

function nameMatchCount(report: RegionPolicyReport): number {
  const counts = report.sourceCounts;
  return counts.nameFlag + counts.nameStrong + counts.nameWeak;
}

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

async function loadSettings() {
  loadingSettings.value = true;
  loadError.value = "";
  try {
    const [settings, defaults] = await Promise.all([
      api.getSettings(),
      api.rulePostprocessDefaults().catch(() => null),
    ]);
    if (defaults?.defaults) {
      defaultsProfile.value = cloneRulePostprocessProfile(defaults.defaults);
    }
    commitSettings({
      ...DEFAULT_SETTINGS,
      ...settings,
      regionPriority: [...(settings.regionPriority ?? [])],
      rulePostprocess: mergeRulePostprocessProfile(
        settings.rulePostprocess,
        defaultsProfile.value,
      ),
    });
    syncAllTextFields();
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    loadError.value = message;
    emit("notify", t("加载规则后处理方案失败：{reason}", { reason: message }), "err");
  } finally {
    loadingSettings.value = false;
  }
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function isHttpUrl(raw: string): boolean {
  if (!raw || raw.length > 1024) return false;
  try {
    const url = new URL(raw);
    return (
      (url.protocol === "http:" || url.protocol === "https:") &&
      Boolean(url.hostname) &&
      !url.username &&
      !url.password
    );
  } catch {
    return false;
  }
}

function validateSelectorLists(): string {
  for (const key of SELECTOR_KEYS) {
    const items = parseLineList(selectorTexts[key]);
    if (items.length > 200) return t("选择器策略条目过多（最多 200 个）");
    for (const item of items) {
      if (item.length > 80) return t("选择器名称不能超过 80 个字符");
      if (/[\u0000-\u001f\u007f]/.test(item)) return t("选择器名称不能包含控制字符");
    }
  }
  return "";
}

function validatePreferredRows(): string {
  let count = 0;
  for (const row of preferredRows.value) {
    const selector = row.selector.trim();
    const codes = parseRegionCodes(row.regions);
    if (!selector && !row.regions.trim()) continue;
    if (!selector) return t("填写偏好地区时选择器名称不能为空");
    if (selector.length > 80) return t("选择器名称不能超过 80 个字符");
    if (/[\u0000-\u001f\u007f]/.test(selector)) return t("选择器名称不能包含控制字符");
    if (!codes.length) return t("偏好地区需填写至少一个两位 ISO 地区代码");
    if (codes.some((code) => !/^[A-Z]{2}$/.test(code))) {
      return t("偏好地区需为以逗号分隔的两位 ISO 地区代码（如 HK, JP）");
    }
    count += 1;
    if (count > 200) return t("选择器策略条目过多（最多 200 个）");
  }
  return "";
}

function validateAliases(): string {
  const seen = new Set<string>();
  let count = 0;
  for (const alias of form.rulePostprocess.regionAliases) {
    const token = alias.token.trim();
    const iso2 = alias.iso2.trim().toUpperCase();
    if (!token && !iso2) continue;
    if (!token) return t("自定义识别词不能为空");
    if (token.length > 40) return t("自定义识别词长度不能超过 40 个字符");
    if (/[\u0000-\u001f\u007f]/.test(token)) return t("自定义识别词不能包含控制字符");
    if (!/^[A-Z]{2}$/.test(iso2)) return t("自定义识别词的地区代码需为两位字母（如 JP、US、HK）");
    const lower = token.toLowerCase();
    if (!seen.has(lower)) {
      seen.add(lower);
      count += 1;
      if (count > 256) return t("自定义识别词数量不能超过 256 个");
    }
  }
  return "";
}

function validateExtraRules(): string {
  const lines = extraRulesText.value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  const unique = new Set<string>();
  for (let index = 0; index < lines.length; index++) {
    const rule = lines[index];
    if (rule === undefined) continue;
    if (rule.length > 512) return t("追加规则不能超过 512 个字符");
    if (/[\u0000-\u001f\u007f]/.test(rule)) return t("追加规则不能包含控制字符");
    const parts = rule.split(",").map((part) => part.trim());
    if (parts.length < 2 || parts.some((part) => !part)) {
      return t("第 {line} 条追加规则格式无效：需至少包含两个非空字段并用逗号分隔", {
        line: index + 1,
      });
    }
    unique.add(rule);
    if (unique.size > 200) return t("追加规则不能超过 200 条");
  }
  return "";
}

function validateProfile(): Record<string, string> {
  const errors: Record<string, string> = {};
  const profile = form.rulePostprocess;
  const baseSource = profile.baseSource.trim().toLowerCase();
  if (!["builtin", "upstream"].includes(baseSource)) {
    errors.baseSource = t("规则基座来源无效");
  }
  const upstreamUrl = profile.upstreamUrl.trim();
  if (baseSource === "upstream" && !isHttpUrl(upstreamUrl)) {
    errors.upstreamUrl = t("自定义上游规则地址需为有效的 http(s) 链接（最多 1024 个字符）");
  }
  const naming = profile.regionNamingFormat.trim();
  const allowedPlaceholders = ["{flag}", "{name}", "{name_en}", "{iso}"];
  if (!naming) {
    errors.namingFormat = t("请填写地区组命名格式");
  } else if (naming.length > 64) {
    errors.namingFormat = t("地区组命名格式不能超过 64 个字符");
  } else if (!allowedPlaceholders.some((token) => naming.includes(token))) {
    errors.namingFormat = t("地区组命名格式至少需要包含 {flag}、{name}、{name_en}、{iso} 之一");
  } else {
    let leftover = naming;
    for (const token of allowedPlaceholders) leftover = leftover.split(token).join("");
    if (leftover.includes("{") || leftover.includes("}")) {
      errors.namingFormat = t("地区组命名格式包含不支持的占位符（支持 {flag}、{name}、{name_en}、{iso}）");
    }
  }
  const fallbackName = profile.regionFallbackName.trim();
  if (!fallbackName) {
    errors.fallbackName = t("请填写兜底分组名称");
  } else if (fallbackName.length > 40) {
    errors.fallbackName = t("兜底分组名称不能超过 40 个字符");
  }
  const template = profile.regionGroupTemplate;
  if (!["select", "url-test", "fallback", "load-balance"].includes(template.type)) {
    errors.template = t("地区组类型无效（支持 select / url-test / fallback / load-balance）");
  } else {
    const url = template.url.trim();
    if (template.type !== "select" && !isHttpUrl(url)) {
      errors.template = t("地区组测试地址需为有效的 http(s) 链接（最多 1024 个字符）");
    } else if (url && !isHttpUrl(url)) {
      errors.template = t("地区组测试地址需为有效的 http(s) 链接（最多 1024 个字符）");
    } else if (!inRange(template.interval, 10, 86400)) {
      errors.template = t("测速间隔需为 10–86400 秒的整数");
    } else if (
      template.timeout !== null &&
      template.timeout !== undefined &&
      !inRange(template.timeout, 1, 120)
    ) {
      errors.template = t("测速超时需为 1–120 秒的整数");
    } else if (!inRange(template.tolerance, 0, 5000)) {
      errors.template = t("测速容差需为 0–5000 毫秒的整数");
    }
  }
  const selectorError = validateSelectorLists();
  if (selectorError) errors.selectors = selectorError;
  const preferredError = validatePreferredRows();
  if (preferredError) errors.preferred = preferredError;
  const aliasError = validateAliases();
  if (aliasError) errors.aliases = aliasError;
  const extraRuleError = validateExtraRules();
  if (extraRuleError) errors.extraRules = extraRuleError;
  return errors;
}

function collectSettingsErrors(): Record<string, string> {
  const errors: Record<string, string> = { ...validateProfile() };
  const publicBase = form.publicBaseUrl.trim();
  if (publicBase) {
    let valid = false;
    if (publicBase.length <= 512) {
      try {
        const url = new URL(publicBase);
        valid =
          (url.protocol === "http:" || url.protocol === "https:") &&
          Boolean(url.hostname) &&
          !url.username &&
          !url.password &&
          !url.search &&
          !url.hash &&
          (url.pathname === "/" || url.pathname === "");
      } catch {
        valid = false;
      }
    }
    if (!valid) {
      errors.publicBaseUrl = t("公开访问基址需为 http(s)://域名[:端口] 格式，不要带路径或参数（最多 512 个字符）");
    }
  }
  const priorityCodes = parseRegionCodes(regionPriorityText.value);
  if (priorityCodes.some((code) => !/^[A-Z]{2}$/.test(code))) {
    errors.regionPriority = t("地区优先级需为以逗号分隔的两位 ISO 地区代码（如 HK, US, DE）");
  }
  if (!["auto", "self_hosted", "mirror"].includes(form.builtinFetchMode)) {
    errors.builtinFetchMode = t("内置规则拉取方式无效");
  }
  if (!["name_first", "geo_first"].includes(form.regionPolicyConflict)) {
    errors.regionPolicyConflict = t("名称与归属地冲突策略无效");
  }
  return errors;
}

function buildDraftProfile(): RulePostprocessProfile {
  const profile = form.rulePostprocess;
  const template = profile.regionGroupTemplate;
  const timeout =
    typeof template.timeout === "number" && template.timeout > 0 ? template.timeout : null;
  return {
    baseSource: profile.baseSource.trim().toLowerCase() || "builtin",
    upstreamUrl: profile.upstreamUrl.trim(),
    regionNamingFormat: profile.regionNamingFormat.trim(),
    regionFallbackName: profile.regionFallbackName.trim(),
    regionFallbackEnabled: Boolean(profile.regionFallbackEnabled),
    regionPruneUnused: Boolean(profile.regionPruneUnused),
    regionGroupTemplate: {
      type: template.type,
      url: template.url.trim(),
      interval: Number.isInteger(template.interval) ? template.interval : 300,
      timeout,
      tolerance: Number.isInteger(template.tolerance) ? template.tolerance : 0,
    },
    regionSelectors: {
      all: parseLineList(selectorTexts.all),
      regions: parseLineList(selectorTexts.regions),
      append: parseLineList(selectorTexts.append),
      keep: parseLineList(selectorTexts.keep),
      none: parseLineList(selectorTexts.none),
      preferred: parsePreferredRows(),
    },
    regionAliases: profile.regionAliases
      .map((item) => ({ token: item.token.trim(), iso2: item.iso2.trim().toUpperCase() }))
      .filter((item) => Boolean(item.token || item.iso2)),
    extraRules: parseLineList(extraRulesText.value),
  };
}

function settingsPayload(): RuntimeSettings {
  return {
    ...form,
    publicBaseUrl: form.publicBaseUrl.trim(),
    regionPriority: parseRegionCodes(regionPriorityText.value),
    rulePostprocess: buildDraftProfile(),
  };
}

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("rule-postprocess-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

function mapServerErrorToField(message: string): string | null {
  if (/自定义上游规则地址/.test(message)) return "upstreamUrl";
  if (/规则基座来源/.test(message)) return "baseSource";
  if (/命名格式/.test(message)) return "namingFormat";
  if (/兜底分组/.test(message)) return "fallbackName";
  if (/地区组测试地址|地区组类型|测速/.test(message)) return "template";
  if (/偏好地区/.test(message)) return "preferred";
  if (/选择器/.test(message)) return "selectors";
  if (/自定义识别词/.test(message)) return "aliases";
  if (/追加规则/.test(message)) return "extraRules";
  if (/公开访问基址|公开.*基址/.test(message)) return "publicBaseUrl";
  if (/地区优先级|地区代码/.test(message)) return "regionPriority";
  return null;
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  const errors = collectSettingsErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings(settingsPayload());
    commitSettings({
      ...DEFAULT_SETTINGS,
      ...saved,
      regionPriority: [...(saved.regionPriority ?? [])],
      rulePostprocess: mergeRulePostprocessProfile(saved.rulePostprocess, defaultsProfile.value),
    });
    syncAllTextFields();
    emit("notify", t("规则后处理方案已保存并立即生效"), "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    const field = mapServerErrorToField(message);
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await scrollToFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document
        .getElementById("rule-postprocess-form")
        ?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !settingsDirty.value) return;
  resetSettings();
  syncAllTextFields();
  clearFieldErrors();
  saveError.value = "";
  emit("notify", t("已放弃未保存的更改"), "ok");
}

async function restoreDefaults() {
  if (saving.value) return;
  try {
    const result = await api.rulePostprocessDefaults();
    if (result?.defaults) {
      defaultsProfile.value = cloneRulePostprocessProfile(result.defaults);
    }
  } catch {
    // Keep the cached defaults when the refresh fails.
  }
  form.rulePostprocess = cloneRulePostprocessProfile(defaultsProfile.value);
  form.regionPolicyGeoFallback = DEFAULT_SETTINGS.regionPolicyGeoFallback;
  form.regionPolicyConflict = DEFAULT_SETTINGS.regionPolicyConflict;
  form.regionPriority = [...DEFAULT_SETTINGS.regionPriority];
  syncPriorityText();
  syncProfileTextFields();
  clearFieldErrors();
  saveError.value = "";
  emit("notify", t("已恢复默认后处理方案到草稿，保存后生效"), "ok");
}

const exportOpen = ref(false);
const exportDocument = computed(() =>
  buildRulePostprocessShareDocument(buildDraftProfile(), {
    regionPolicyGeoFallback: form.regionPolicyGeoFallback,
    regionPolicyConflict: form.regionPolicyConflict,
    regionPriority: parseRegionCodes(regionPriorityText.value),
  }),
);
const exportText = computed(() => JSON.stringify(exportDocument.value, null, 2));

function openExport() {
  exportOpen.value = true;
}

function exportFileName(): string {
  const now = new Date();
  const pad = (value: number) => String(value).padStart(2, "0");
  return `subgate-rule-postprocess-${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}.json`;
}

async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back to the legacy selection copy below.
  }
  try {
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.setAttribute("readonly", "");
    textarea.style.position = "fixed";
    textarea.style.top = "-1000px";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.focus();
    textarea.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

async function copyExport() {
  const ok = await copyText(exportText.value);
  emit(
    "notify",
    ok ? t("已复制到剪贴板") : t("复制失败，请手动选择文本复制"),
    ok ? "ok" : "err",
  );
}

function downloadExport() {
  try {
    const blob = new Blob([exportText.value], { type: "application/json;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = exportFileName();
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(url);
    emit("notify", t("已开始下载方案文件"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("下载失败：{reason}", { reason: err instanceof Error ? err.message : t("未知错误") }),
      "err",
    );
  }
}

const importOpen = ref(false);
const importText = ref("");
const importError = ref("");
const importFileInput = ref<HTMLInputElement | null>(null);

function openImport() {
  importOpen.value = true;
  importError.value = "";
}

function chooseImportFile() {
  importFileInput.value?.click();
}

async function onImportFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;
  if (file.size > 1024 * 1024) {
    importError.value = t("方案文件不能超过 1 MB");
    return;
  }
  try {
    importText.value = await file.text();
    importError.value = "";
  } catch (err) {
    importError.value = t("读取文件失败：{reason}", {
      reason: err instanceof Error ? err.message : t("未知错误"),
    });
  }
}

function shareErrorMessage(code: RulePostprocessShareErrorCode): string {
  switch (code) {
    case "invalid_json":
      return t("导入内容不是有效的 JSON");
    case "unsupported_format":
      return t("不支持的配置文件格式（需要 Subgate 规则后处理方案）");
    case "unsupported_version":
      return t("方案版本不受支持，当前仅支持版本 1");
    case "missing_profile":
      return t("配置文件缺少后处理方案内容");
    default:
      return t("导入失败");
  }
}

function applyImport() {
  if (saving.value) return;
  const raw = importText.value.trim();
  if (!raw) {
    importError.value = t("请粘贴方案 JSON 或选择方案文件");
    return;
  }
  const parsed = parseRulePostprocessShare(raw);
  if (!parsed.ok) {
    importError.value = shareErrorMessage(parsed.code);
    return;
  }
  form.rulePostprocess = mergeRulePostprocessProfile(parsed.profile, defaultsProfile.value);
  if (typeof parsed.options.regionPolicyGeoFallback === "boolean") {
    form.regionPolicyGeoFallback = parsed.options.regionPolicyGeoFallback;
  }
  if (
    parsed.options.regionPolicyConflict === "name_first" ||
    parsed.options.regionPolicyConflict === "geo_first"
  ) {
    form.regionPolicyConflict = parsed.options.regionPolicyConflict;
  }
  if (Array.isArray(parsed.options.regionPriority)) {
    form.regionPriority = parseRegionCodes(parsed.options.regionPriority.join(", "));
    syncPriorityText();
  }
  syncProfileTextFields();
  clearFieldErrors();
  saveError.value = "";
  importOpen.value = false;
  importText.value = "";
  importError.value = "";
  emit("notify", t("已导入方案到草稿，请确认后保存生效"), "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <DraftSaveBar
      v-if="settingsDirty"
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('保存后立即生效，支持 Ctrl/⌘ + S 快捷保存')"
      :compact-hint="t('保存后立即生效')"
      :save-label="t('保存方案')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loadingSettings && !loaded" :label="t('正在加载规则后处理方案...')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">
        {{ t("加载规则后处理方案失败：{error}", { error: loadError }) }}
      </p>
      <UiButton type="button" @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <template v-else>
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--blue">
            <SlidersHorizontal class="h-3.5 w-3.5" />
          </span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("规则后处理") }}</h2>
            <p class="st-card-meta">
              {{
                t(
                  "基于内置基座或自定义上游规则做网关侧后处理：按实际节点动态生成地区分组、改写选择器、追加自定义规则。方案可导出为 JSON，与其他 Subgate 用户互相分享。",
                )
              }}
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton type="button" variant="quiet" size="sm" @click="openDiagnostics">
            <RefreshCw class="h-3.5 w-3.5" />
            {{ t("查看最近诊断") }}
          </UiButton>
          <UiButton type="button" variant="quiet" size="sm" @click="openImport">
            <Upload class="h-3.5 w-3.5" />
            {{ t("导入方案") }}
          </UiButton>
          <UiButton type="button" variant="quiet" size="sm" @click="openExport">
            <Share2 class="h-3.5 w-3.5" />
            {{ t("导出方案") }}
          </UiButton>
        </div>
      </section>

      <form id="rule-postprocess-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('保存规则后处理方案失败：{error}', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="rule-postprocess-base" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue">
                <Globe2 class="h-3.5 w-3.5" />
              </span>
              <h3>{{ t("规则基座与地区识别") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body space-y-3">
            <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
              <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">{{ t("启用内置规则") }}</h4>
                    <p class="st-settings-block-desc">
                      {{ t("允许公开页使用内置的 Subgate 通用规则及网关侧动态地区分组") }}
                    </p>
                  </div>
                  <div class="flex shrink-0 items-center gap-2.5">
                    <UiSwitch v-model="form.builtinRulesEnabled" :label="t('启用内置规则')" />
                  </div>
                </div>
              </div>
              <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">{{ t("节点归属地补位") }}</h4>
                    <p class="st-settings-block-desc">
                      {{ t("节点名称无法判断地区时，按节点服务器 IP 归属地补位；沿用「防护与日志 → IP 归属地」的查询模式") }}
                    </p>
                  </div>
                  <div class="flex shrink-0 items-center gap-2.5">
                    <UiSwitch
                      v-model="form.regionPolicyGeoFallback"
                      :label="t('启用节点归属地补位')"
                    />
                  </div>
                </div>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("规则基座来源") }}</label>
                <UiSelect
                  v-model="baseSourceValue"
                  :options="BASE_SOURCE_OPTIONS"
                  :aria-label="t('规则基座来源')"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.baseSource) }"
                  :aria-invalid="Boolean(fieldErrors.baseSource)"
                />
                <p v-if="fieldErrors.baseSource" class="st-field-error" role="alert">
                  {{ fieldErrors.baseSource }}
                </p>
                <p v-else class="st-hint">
                  {{ t("内置基座由 Subgate 维护并随版本更新；选择自定义上游后，会直接抓取该地址的规则并在网关侧执行同样的后处理") }}
                </p>
              </div>
              <div>
                <label
                  class="st-label"
                  :class="{ 'st-label--required': form.rulePostprocess.baseSource === 'upstream' }"
                >
                  {{ t("自定义上游规则地址") }}
                </label>
                <el-input
                  v-model="form.rulePostprocess.upstreamUrl"
                  :disabled="form.rulePostprocess.baseSource !== 'upstream'"
                  :aria-label="t('自定义上游规则地址')"
                  class="mono"
                  placeholder="https://example.com/rules.ini"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.upstreamUrl) }"
                  :aria-invalid="Boolean(fieldErrors.upstreamUrl)"
                />
                <p v-if="fieldErrors.upstreamUrl" class="st-field-error" role="alert">
                  {{ fieldErrors.upstreamUrl }}
                </p>
                <p v-else class="st-hint">
                  {{ t("支持返回 ACL4SSR .ini 的 http(s) 地址（最多 1024 个字符）；仅在「自定义上游规则」时启用") }}
                </p>
              </div>
              <div>
                <label class="st-label">{{ t("内置规则拉取方式") }}</label>
                <UiSelect
                  v-model="builtinFetchModeValue"
                  :options="BUILTIN_FETCH_MODE_OPTIONS"
                  :aria-label="t('内置规则拉取方式')"
                />
                <p class="st-hint">
                  {{ t("自动模式：填写公开访问基址时由本站提供静态基座，否则镜像上游 ACL4SSR 地址") }}
                </p>
              </div>
              <div>
                <label class="st-label">{{ t("名称与归属地冲突策略") }}</label>
                <UiSelect
                  v-model="regionConflictValue"
                  :options="CONFLICT_POLICY_OPTIONS"
                  :aria-label="t('名称与归属地冲突策略')"
                />
                <p class="st-hint">
                  {{ t("名称优先：旗帜或完整国名优先，仅弱信号或无信号时采用服务器归属地；归属地优先：服务器所在国覆盖名称") }}
                </p>
              </div>
              <div>
                <label class="st-label">{{ t("公开访问基址") }}</label>
                <el-input
                  v-model="form.publicBaseUrl"
                  :aria-label="t('公开访问基址')"
                  class="mono"
                  placeholder="https://sub.example.com"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.publicBaseUrl) }"
                  :aria-invalid="Boolean(fieldErrors.publicBaseUrl)"
                />
                <p v-if="fieldErrors.publicBaseUrl" class="st-field-error" role="alert">
                  {{ fieldErrors.publicBaseUrl }}
                </p>
                <p v-else class="st-hint">
                  {{ t("用于生成内置规则配置地址；留空时使用内置标识地址并镜像到上游") }}
                </p>
              </div>
              <div>
                <label class="st-label">{{ t("地区分组优先级") }}</label>
                <el-input
                  :model-value="regionPriorityText"
                  :aria-label="t('地区分组优先级')"
                  class="mono"
                  placeholder="HK, TW, JP, SG, US, DE"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.regionPriority) }"
                  :aria-invalid="Boolean(fieldErrors.regionPriority)"
                  @update:model-value="onPriorityInput"
                />
                <p v-if="fieldErrors.regionPriority" class="st-field-error" role="alert">
                  {{ fieldErrors.regionPriority }}
                </p>
                <p v-else class="st-hint">
                  {{ t("以逗号分隔的两位 ISO 地区代码，仅调整新建地区组的顺序；留空使用内置顺序") }}
                </p>
              </div>
            </div>
            <p class="st-hint">
              {{
                t(
                  "规则基座与后处理配置会参与缓存指纹，保存后自动使旧缓存失效；IP 归属地查询模式请在「防护与日志 → IP 归属地」中配置。",
                )
              }}
            </p>
          </div>
        </section>

        <section id="rule-postprocess-regions" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal">
                <Layers class="h-3.5 w-3.5" />
              </span>
              <h3>{{ t("地区分组生成") }}</h3>
            </div>
            <UiButton type="button" variant="quiet" size="sm" @click="restoreDefaults">
              <RotateCcw class="h-3.5 w-3.5" />
              {{ t("恢复默认方案") }}
            </UiButton>
          </header>
          <div class="st-settings-section-body space-y-3">
            <p class="st-hint">
              {{
                t(
                  "地区分组完全按当前订阅中实际存在的节点动态生成，不会保留没有节点的固定国家分组；模板或上游遗留的空地区组与引用会被清理。",
                )
              }}
            </p>
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("地区组命名格式") }}</label>
                <el-input
                  v-model="form.rulePostprocess.regionNamingFormat"
                  :aria-label="t('地区组命名格式')"
                  class="mono"
                  :placeholder="t('{flag} {name}节点')"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.namingFormat) }"
                  :aria-invalid="Boolean(fieldErrors.namingFormat)"
                />
                <p v-if="fieldErrors.namingFormat" class="st-field-error" role="alert">
                  {{ fieldErrors.namingFormat }}
                </p>
                <p v-else class="st-hint">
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
                  v-model="form.rulePostprocess.regionFallbackName"
                  :aria-label="t('兜底分组名称')"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.fallbackName) }"
                  :aria-invalid="Boolean(fieldErrors.fallbackName)"
                />
                <p v-if="fieldErrors.fallbackName" class="st-field-error" role="alert">
                  {{ fieldErrors.fallbackName }}
                </p>
                <p v-else class="st-hint">
                  {{ t("名称无法识别且无归属地信息的节点会归入该分组；关闭兜底开关后不再生成") }}
                </p>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
              <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">{{ t("生成兜底分组") }}</h4>
                    <p class="st-settings-block-desc">
                      {{ t("存在未识别节点时生成兜底分组；没有未识别节点时仍会自动移除") }}
                    </p>
                  </div>
                  <div class="flex shrink-0 items-center gap-2.5">
                    <UiSwitch
                      v-model="form.rulePostprocess.regionFallbackEnabled"
                      :label="t('启用兜底分组')"
                    />
                  </div>
                </div>
              </div>
              <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
                <div class="flex items-start justify-between gap-4">
                  <div>
                    <h4 class="st-settings-block-title">{{ t("裁剪无节点的地区组") }}</h4>
                    <p class="st-settings-block-desc">
                      {{ t("移除当前订阅中没有节点的模板/上游地区组，以及选择器中的失效引用") }}
                    </p>
                  </div>
                  <div class="flex shrink-0 items-center gap-2.5">
                    <UiSwitch
                      v-model="form.rulePostprocess.regionPruneUnused"
                      :label="t('裁剪空地区组')"
                    />
                  </div>
                </div>
              </div>
            </div>

            <div class="st-settings-block space-y-3 rounded-card border border-line bg-surface p-3.5">
              <div>
                <h4 class="st-settings-block-title">{{ t("地区组测速模板") }}</h4>
                <p class="st-settings-block-desc">
                  {{ t("动态生成的地区组使用该模板参数；选择 select 类型时不使用测速参数") }}
                </p>
              </div>
              <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-3">
                <div>
                  <label class="st-label">{{ t("模板类型") }}</label>
                  <UiSelect
                    v-model="templateTypeValue"
                    :options="TEMPLATE_TYPE_OPTIONS"
                    :aria-label="t('地区组模板类型')"
                  />
                </div>
                <div>
                  <label class="st-label">{{ t("测试地址") }}</label>
                  <el-input
                    v-model="form.rulePostprocess.regionGroupTemplate.url"
                    :disabled="form.rulePostprocess.regionGroupTemplate.type === 'select'"
                    :aria-label="t('地区组测试地址')"
                    class="mono"
                    placeholder="http://www.gstatic.com/generate_204"
                  />
                </div>
                <div>
                  <label class="st-label">{{ t("测速间隔（秒）") }}</label>
                  <el-input-number
                    v-model="form.rulePostprocess.regionGroupTemplate.interval"
                    :disabled="form.rulePostprocess.regionGroupTemplate.type === 'select'"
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
                    v-model="templateTimeout"
                    :disabled="form.rulePostprocess.regionGroupTemplate.type === 'select'"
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
                    v-model="form.rulePostprocess.regionGroupTemplate.tolerance"
                    :disabled="form.rulePostprocess.regionGroupTemplate.type === 'select'"
                    :min="0"
                    :max="5000"
                    :step="10"
                    :aria-label="t('测速容差（毫秒）')"
                    class="st-el-number mono"
                  />
                </div>
              </div>
              <p v-if="fieldErrors.template" class="st-field-error" role="alert">
                {{ fieldErrors.template }}
              </p>
            </div>
          </div>
        </section>

        <section id="rule-postprocess-selectors" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--violet">
                <ListFilter class="h-3.5 w-3.5" />
              </span>
              <h3>{{ t("选择器策略") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body space-y-3">
            <p class="st-hint">
              {{
                t(
                  "按选择器名称指定地区组引用方式，每行填写一个选择器名称；未列出的选择器会按原有引用数量自动判断（引用多个地区组时追加，否则保持原样）。",
                )
              }}
            </p>
            <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
              <div>
                <label class="st-label">{{ t("全量地区组（all）") }}</label>
                <el-input
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 5 }"
                  :model-value="selectorTexts.all"
                  :aria-label="t('全量地区组选择器')"
                  @update:model-value="onAllSelectorInput"
                />
                <p class="st-hint">
                  {{ t("在保留原有成员的基础上引用全部地区组（含非空兜底分组）") }}
                </p>
              </div>
              <div>
                <label class="st-label">{{ t("仅地区组（regions）") }}</label>
                <el-input
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 5 }"
                  :model-value="selectorTexts.regions"
                  :aria-label="t('仅地区组选择器')"
                  @update:model-value="onRegionsSelectorInput"
                />
                <p class="st-hint">
                  {{ t("将成员替换为当前全部地区组（含非空兜底分组），移除其他引用") }}
                </p>
              </div>
              <div>
                <label class="st-label">{{ t("追加地区组（append）") }}</label>
                <el-input
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 5 }"
                  :model-value="selectorTexts.append"
                  :aria-label="t('追加地区组选择器')"
                  @update:model-value="onAppendSelectorInput"
                />
                <p class="st-hint">{{ t("在保留原有成员的基础上追加当前地区组（不含兜底分组）") }}</p>
              </div>
              <div>
                <label class="st-label">{{ t("保持原样（keep）") }}</label>
                <el-input
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 5 }"
                  :model-value="selectorTexts.keep"
                  :aria-label="t('保持原样选择器')"
                  @update:model-value="onKeepSelectorInput"
                />
                <p class="st-hint">{{ t("保持选择器原有成员不变，不自动增删地区组引用") }}</p>
              </div>
              <div>
                <label class="st-label">{{ t("不追加（none）") }}</label>
                <el-input
                  type="textarea"
                  :autosize="{ minRows: 2, maxRows: 5 }"
                  :model-value="selectorTexts.none"
                  :aria-label="t('不追加选择器')"
                  @update:model-value="onNoneSelectorInput"
                />
                <p class="st-hint">
                  {{ t("不处理该选择器的地区引用（空组裁剪仍可能移除失效引用）") }}
                </p>
              </div>
            </div>
            <p v-if="fieldErrors.selectors" class="st-field-error" role="alert">
              {{ fieldErrors.selectors }}
            </p>

            <div class="st-settings-block space-y-3 rounded-card border border-line bg-surface p-3.5">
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
                <UiButton type="button" variant="quiet" size="sm" @click="addPreferredRow">
                  <Plus class="h-3.5 w-3.5" />
                  {{ t("添加偏好地区") }}
                </UiButton>
              </div>
              <p v-if="!preferredRows.length" class="st-hint">
                {{ t("还没有偏好地区规则") }}
              </p>
              <div v-else class="space-y-2">
                <div
                  v-for="(row, index) in preferredRows"
                  :key="'preferred-' + index"
                  class="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]"
                >
                  <el-input
                    :model-value="row.selector"
                    :aria-label="t('选择器名称')"
                    :placeholder="t('选择器名称')"
                    @update:model-value="updatePreferredRow(index, 'selector', $event)"
                  />
                  <el-input
                    :model-value="row.regions"
                    :aria-label="t('偏好地区代码')"
                    placeholder="TW, HK"
                    class="mono"
                    @update:model-value="updatePreferredRow(index, 'regions', $event)"
                  />
                  <UiButton
                    type="button"
                    variant="quiet"
                    size="sm"
                    :aria-label="t('删除偏好地区')"
                    :title="t('删除偏好地区')"
                    @click="removePreferredRow(index)"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                  </UiButton>
                </div>
              </div>
              <p v-if="fieldErrors.preferred" class="st-field-error" role="alert">
                {{ fieldErrors.preferred }}
              </p>
            </div>
          </div>
        </section>

        <section id="rule-postprocess-aliases" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--amber">
                <MapPin class="h-3.5 w-3.5" />
              </span>
              <h3>{{ t("自定义地区识别词") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body space-y-3">
            <p class="st-hint">
              {{
                t(
                  "节点名称命中这些词时直接归入对应地区，优先于内置别名；适合把机场自定义命名映射到国家或地区。",
                )
              }}
            </p>
            <div v-if="form.rulePostprocess.regionAliases.length" class="space-y-2">
              <div
                v-for="(alias, index) in form.rulePostprocess.regionAliases"
                :key="'alias-' + index"
                class="grid grid-cols-1 items-start gap-2 sm:grid-cols-[minmax(0,1fr)_10rem_auto]"
              >
                <el-input
                  :model-value="alias.token"
                  :aria-label="t('自定义识别词')"
                  :placeholder="t('例如：甲骨文')"
                  @update:model-value="updateAliasToken(index, $event)"
                />
                <el-input
                  :model-value="alias.iso2"
                  :aria-label="t('对应地区代码')"
                  placeholder="US"
                  maxlength="2"
                  class="mono"
                  @update:model-value="updateAliasIso2(index, $event)"
                />
                <UiButton
                  type="button"
                  variant="quiet"
                  size="sm"
                  :aria-label="t('删除识别词')"
                  :title="t('删除识别词')"
                  @click="removeAlias(index)"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </UiButton>
              </div>
            </div>
            <p v-else class="st-hint">{{ t("还没有自定义识别词") }}</p>
            <UiButton type="button" variant="quiet" size="sm" @click="addAlias">
              <Plus class="h-3.5 w-3.5" />
              {{ t("添加识别词") }}
            </UiButton>
            <p v-if="fieldErrors.aliases" class="st-field-error" role="alert">
              {{ fieldErrors.aliases }}
            </p>
            <p class="st-hint">
              {{
                t(
                  "地区代码为两位 ISO 3166-1 代码（如 JP、US、HK、TW），保存时由服务端校验是否在支持词表中",
                )
              }}
            </p>
          </div>
        </section>

        <section id="rule-postprocess-extra" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--violet">
                <Sparkles class="h-3.5 w-3.5" />
              </span>
              <h3>{{ t("追加规则") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body space-y-3">
            <p class="st-hint">
              {{
                t(
                  "每行一条 Clash 规则，保存后插入 MATCH / FINAL 之前并自动去重；地区分组可在规则中直接引用动态生成的地区组名称。",
                )
              }}
            </p>
            <div>
              <label class="st-label">{{ t("自定义规则列表") }}</label>
              <el-input
                type="textarea"
                :rows="6"
                :model-value="extraRulesText"
                :aria-label="t('追加规则')"
                class="mono"
                :placeholder="t('例如：DOMAIN-SUFFIX,example.com,🚀 节点选择')"
                @update:model-value="updateExtraRulesText"
              />
              <p v-if="fieldErrors.extraRules" class="st-field-error" role="alert">
                {{ fieldErrors.extraRules }}
              </p>
              <p v-else class="st-hint">
                {{ t("当前共 {count} 条追加规则（最多 200 条）", { count: extraRuleCount }) }}
              </p>
            </div>
          </div>
        </section>
      </form>
    </template>

    <UiDialog
      :open="exportOpen"
      size="lg"
      :title="t('导出后处理方案')"
      :description="t('仅包含规则后处理方案与地区识别选项，不包含站点地址、后端 Token、远程配置等实例私有配置。')"
      @update:open="(value) => !value && (exportOpen = false)"
    >
      <div class="space-y-3">
        <el-input
          :model-value="exportText"
          type="textarea"
          :rows="16"
          readonly
          class="mono"
          :aria-label="t('方案 JSON')"
        />
        <p class="st-hint">
          {{ t("可复制 JSON 发送给其他 Subgate 用户，或下载为文件保存。对端在「规则后处理 → 导入方案」中粘贴即可。") }}
        </p>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="exportOpen = false">
          {{ t("关闭") }}
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="copyExport">
          <Share2 class="h-3.5 w-3.5" />
          {{ t("复制 JSON") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="downloadExport">
          <Download class="h-3.5 w-3.5" />
          {{ t("下载 JSON") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="importOpen"
      size="lg"
      :title="t('导入后处理方案')"
      :description="t('粘贴或选择由 Subgate 导出的方案 JSON。导入只会写入当前草稿，点击「保存方案」后才会生效。')"
      @update:open="(value) => !value && !saving && (importOpen = false)"
    >
      <div class="space-y-3">
        <input
          ref="importFileInput"
          type="file"
          accept=".json,application/json"
          class="hidden"
          @change="onImportFileChange"
        />
        <div class="flex flex-wrap items-center gap-2">
          <UiButton type="button" variant="quiet" size="sm" @click="chooseImportFile">
            <Upload class="h-3.5 w-3.5" />
            {{ t("选择 JSON 文件") }}
          </UiButton>
          <span class="st-hint">{{ t("支持完整导出文件，也支持仅包含方案字段的 JSON 对象") }}</span>
        </div>
        <el-input
          v-model="importText"
          type="textarea"
          :rows="12"
          class="mono"
          :aria-label="t('方案 JSON')"
          :placeholder="t('在此粘贴方案 JSON')"
        />
        <p v-if="importError" class="st-field-error" role="alert">{{ importError }}</p>
      </div>
      <template #footer>
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :disabled="saving"
          @click="importOpen = false"
        >
          {{ t("取消") }}
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :disabled="saving || !importText.trim()"
          @click="applyImport"
        >
          {{ t("导入到草稿") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="diagnosticsOpen"
      size="lg"
      :title="t('地区识别诊断')"
      :description="t('仅保留最近 24 次内置规则转换的聚合统计，数据仅存于内存，不包含节点名称或服务器地址。')"
      @update:open="(value) => !value && (diagnosticsOpen = false)"
    >
      <div v-if="diagnosticsLoading" class="py-8 text-center text-sm text-ink-3">
        {{ t("正在加载诊断...") }}
      </div>
      <div v-else-if="diagnosticsError" class="flex flex-col items-center gap-3 py-8 text-center">
        <p class="text-sm text-danger">{{ t("加载诊断失败：{error}", { error: diagnosticsError }) }}</p>
        <UiButton type="button" variant="quiet" size="sm" @click="loadDiagnostics">
          {{ t("重试") }}
        </UiButton>
      </div>
      <div v-else-if="!diagnosticsEntries.length" class="py-8 text-center text-sm text-ink-3">
        {{
          t(
            "暂无诊断记录。使用公开页选择「Subgate 通用规则」并完成一次 Clash 转换后，这里会显示识别统计。",
          )
        }}
      </div>
      <UiScrollArea v-else class="max-h-[60vh]" axis="y">
        <ul class="space-y-2.5 p-0.5">
          <li
            v-for="(entry, index) in diagnosticsEntries"
            :key="entry.ts + '-' + index"
            class="rounded-field border border-line bg-surface p-3"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <strong class="text-sm text-ink">{{ formatTime(entry.ts) }}</strong>
              <span class="mono text-[11px] text-ink-3">
                {{ entry.report.ruleId ?? "" }} · {{ entry.report.durationMs }} ms
              </span>
            </div>
            <div v-if="countryEntries(entry.report).length" class="mt-2 flex flex-wrap gap-1.5">
              <el-tag
                v-for="item in countryEntries(entry.report)"
                :key="item.code"
                class="st-pill st-pill--compact"
              >
                {{ countryFlag(item.code) }} {{ item.code }} × {{ item.count }}
              </el-tag>
            </div>
            <dl class="mt-2 grid grid-cols-2 gap-1 text-xs text-ink-3 sm:grid-cols-4">
              <div>{{ t("新建分组") }}: {{ entry.report.groupsCreated.length }}</div>
              <div>{{ t("更新分组") }}: {{ entry.report.groupsUpdated }}</div>
              <div>{{ t("移除分组") }}: {{ entry.report.groupsRemoved }}</div>
              <div>{{ t("名称识别") }}: {{ nameMatchCount(entry.report) }}</div>
              <div>{{ t("归属地补位") }}: {{ entry.report.sourceCounts.serverGeo }}</div>
              <div>{{ t("冲突") }}: {{ entry.report.conflicts }}</div>
              <div>{{ t("未识别") }}: {{ entry.report.unmatched }}</div>
              <div>{{ t("归属地查询") }}: {{ entry.report.geoLookups }}</div>
              <div>{{ t("缓存命中") }}: {{ entry.report.geoCacheHits }}</div>
              <div>{{ t("降级") }}: {{ entry.report.geoDegraded ? t("是") : t("否") }}</div>
            </dl>
            <p
              v-if="entry.report.groupsCreated.length"
              class="mt-1.5 break-words text-xs text-ink-2"
            >
              {{ t("新建分组：{groups}", { groups: entry.report.groupsCreated.join(", ") }) }}
            </p>
            <p v-if="entry.report.fallbackReason" class="mt-1 text-xs text-ink-3">
              {{ t("回退原因：{reason}", { reason: entry.report.fallbackReason }) }}
            </p>
          </li>
        </ul>
      </UiScrollArea>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" :loading="diagnosticsLoading" @click="loadDiagnostics">
          {{ t("刷新") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="diagnosticsOpen = false">
          {{ t("关闭") }}
        </UiButton>
      </template>
    </UiDialog>
  </div>
</template>
