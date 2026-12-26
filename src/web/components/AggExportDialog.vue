<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggOutputFormat, AggProfileView, RemoteConfigItem } from "@shared/types";
import {
  Check,
  Copy,
  ExternalLink,
  Globe,
  Scissors,
  Smartphone,
  Sparkles,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { generateQrSvg } from "@shared/qrcode";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";

const CUSTOM_RULE_VALUE = "__custom__";

const props = withDefaults(
  defineProps<{
    open: boolean;
    profile: AggProfileView | null;
    publicBaseUrl: string;
    publicConvertEnabled: boolean;
    shortLinkEnabled: boolean;
    remoteConfigs: RemoteConfigItem[];
  }>(),
  {
    publicBaseUrl: "",
    publicConvertEnabled: false,
    shortLinkEnabled: false,
    remoteConfigs: () => [],
  },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err"];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
  shortLinkCreated: [];
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

const selectedFormat = ref<AggOutputFormat>("auto");
const selectedRuleMode = ref("");
const customRuleUrl = ref("");

const shortCodeInput = ref("");
const shortNoteInput = ref("");
const creatingShort = ref(false);
const shortUrl = ref("");
const useShortLink = ref(true);
const shortError = ref("");

const normalizedBaseUrl = computed(() => props.publicBaseUrl.trim().replace(/\/+$/, ""));
const hasPublicBase = computed(() => Boolean(normalizedBaseUrl.value));

interface ExportOption {
  value: AggOutputFormat;
  label: string;
  desc: string;
  recommended?: boolean;
}

const exportOptions = computed<ExportOption[]>(() => [
  {
    value: "auto",
    label: t("自动判断客户端"),
    desc: t("自动适配 Clash / Sing-Box / 小火箭"),
    recommended: true,
  },
  {
    value: "clash",
    label: "Clash / Mihomo",
    desc: "Verge · Stash · FlClash",
  },
  {
    value: "singbox",
    label: "Sing-Box",
    desc: "Hiddify · Karing · SFI / SFA",
  },
  {
    value: "base64",
    label: t("Shadowrocket / V2Ray"),
    desc: t("小火箭 · v2rayN · Base64"),
  },
  {
    value: "uri",
    label: t("纯节点链接"),
    desc: t("明文 URI 列表"),
  },
]);

const ruleSelectOptions = computed(() => [
  { value: "", label: t("不使用规则（直接输出聚合节点）") },
  ...props.remoteConfigs.map((item) => ({
    value: item.url,
    label: item.group ? `${item.group} · ${item.label}` : item.label,
  })),
  { value: CUSTOM_RULE_VALUE, label: t("自定义规则链接") },
]);

const effectiveRuleUrl = computed(() => {
  if (!props.publicConvertEnabled) return "";
  if (selectedRuleMode.value === CUSTOM_RULE_VALUE) {
    return customRuleUrl.value.trim();
  }
  return selectedRuleMode.value.trim();
});

const customRuleError = computed(() => {
  if (selectedRuleMode.value !== CUSTOM_RULE_VALUE) return "";
  const raw = customRuleUrl.value.trim();
  if (!raw) return "";
  if (/\s/.test(raw)) return t("规则链接不能包含空白字符");
  if (
    raw.startsWith("http://") ||
    raw.startsWith("https://") ||
    raw.startsWith("/__sg/rules/") ||
    raw.startsWith("/rules/")
  ) {
    return "";
  }
  return t("规则链接需以 http://、https:// 或 /__sg/rules/ 开头");
});

const ruleModeActive = computed(() => Boolean(effectiveRuleUrl.value) && !customRuleError.value);

function mapFormatToSubTarget(format: AggOutputFormat): string {
  switch (format) {
    case "clash":
      return "clash";
    case "singbox":
      return "singbox";
    case "base64":
      return "mixed";
    case "uri":
      return "v2ray";
    default:
      return "auto";
  }
}

const activePath = computed(() => {
  const p = props.profile;
  if (!p || !hasPublicBase.value) return "";
  if (ruleModeActive.value) {
    const resolvedRuleUrl = effectiveRuleUrl.value.startsWith("/")
      ? `${normalizedBaseUrl.value}${effectiveRuleUrl.value}`
      : effectiveRuleUrl.value;
    const sourceAggUrl = `${normalizedBaseUrl.value}${p.link}?target=base64`;
    const params: Array<[string, string]> = [
      ["target", mapFormatToSubTarget(selectedFormat.value)],
      ["url", sourceAggUrl],
      ["config", resolvedRuleUrl],
      ["emoji", "true"],
      ["new_name", "true"],
    ];
    return `/sub?${params.map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join("&")}`;
  }
  return selectedFormat.value === "auto" ? p.link : `${p.link}?target=${selectedFormat.value}`;
});

const activeUrl = computed(() =>
  hasPublicBase.value && activePath.value ? `${normalizedBaseUrl.value}${activePath.value}` : "",
);

const displayUrl = computed(() =>
  useShortLink.value && shortUrl.value ? shortUrl.value : activeUrl.value,
);

const outputBadgeLabel = computed(() => {
  if (useShortLink.value && shortUrl.value) return t("短链订阅");
  if (ruleModeActive.value) return t("规则转换");
  if (selectedFormat.value === "auto") return t("自动识别");
  return exportOptions.value.find((opt) => opt.value === selectedFormat.value)?.label ?? "";
});

const qrData = computed(() => {
  if (!hasPublicBase.value || !displayUrl.value) return null;
  return generateQrSvg(displayUrl.value);
});

function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]!);
  return btoa(binary);
}

const importLinks = computed(() => {
  if (!hasPublicBase.value || !props.profile || !displayUrl.value) return null;
  const name = props.profile.name;
  const targetUrl = displayUrl.value;
  return {
    clash: `clash://install-config?url=${encodeURIComponent(targetUrl)}&name=${encodeURIComponent(name)}`,
    shadowrocket: `sub://${utf8ToBase64(targetUrl)}#${encodeURIComponent(name)}`,
    singbox: `sing-box://import-remote-profile?url=${encodeURIComponent(targetUrl)}#${encodeURIComponent(name)}`,
    open: targetUrl,
  };
});

function initRuleSelection(profile: AggProfileView | null) {
  const rule = (profile?.ruleConfigUrl ?? "").trim();
  if (!rule) {
    selectedRuleMode.value = "";
    customRuleUrl.value = "";
    return;
  }
  const matched = props.remoteConfigs.some((item) => item.url === rule);
  if (matched) {
    selectedRuleMode.value = rule;
    customRuleUrl.value = "";
  } else {
    selectedRuleMode.value = CUSTOM_RULE_VALUE;
    customRuleUrl.value = rule;
  }
}

watch(
  () => [props.open, props.profile?.id] as const,
  ([open]) => {
    if (!open) return;
    selectedFormat.value = "auto";
    initRuleSelection(props.profile);
    shortCodeInput.value = "";
    shortNoteInput.value = "";
    shortUrl.value = "";
    useShortLink.value = true;
    shortError.value = "";
    clearCopyFeedback();
  },
);

watch([selectedFormat, selectedRuleMode, customRuleUrl], () => {
  shortUrl.value = "";
  shortError.value = "";
});

async function copyText(text: string, key: string, msg: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", msg, "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function createShortLink() {
  if (!props.profile || !activePath.value || creatingShort.value) return;
  creatingShort.value = true;
  shortError.value = "";
  try {
    const modeLabel = ruleModeActive.value ? t("规则转换") : t("直接聚合");
    const defaultNote = `${props.profile.name} (${modeLabel})`;
    const created = await api.createShortLink({
      targetPath: activePath.value,
      code: shortCodeInput.value.trim() || undefined,
      note: shortNoteInput.value.trim() || defaultNote,
    });
    shortUrl.value = `${normalizedBaseUrl.value}/d/${created.code}`;
    useShortLink.value = true;
    emit("notify", t("短链订阅已生成"), "ok");
    emit("shortLinkCreated");
  } catch (err) {
    shortError.value = err instanceof Error ? err.message : t("短链生成失败，请稍后重试");
  } finally {
    creatingShort.value = false;
  }
}

function goConfigureBaseUrl() {
  emit("update:open", false);
  emit("openPublicSettings", "base-url");
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="profile ? t('导出订阅 · {name}', { name: profile.name }) : t('导出订阅')"
    :description="t('支持自动识别客户端、自定义分流规则与生成短链订阅')"
    size="lg"
    @update:open="emit('update:open', $event)"
  >
    <div v-if="profile" class="st-exp-body">
      <div v-if="!hasPublicBase" class="st-exp-setup-gate" role="status">
        <span class="st-exp-setup-icon" aria-hidden="true">
          <Globe class="h-5 w-5" />
        </span>
        <h3 class="text-sm font-semibold text-ink">{{ t("请先配置公开访问地址") }}</h3>
        <p class="max-w-md text-xs leading-relaxed text-ink-2">
          {{ t("导出完整订阅链接、二维码、一键导入与规则转换短链前，需要先设置本站公网域名（如 https://sub.example.com）。配置完成后即可直接使用。") }}
        </p>
        <UiButton variant="primary" size="sm" @click="goConfigureBaseUrl">
          {{ t("前往配置公开访问地址") }}
        </UiButton>
      </div>

      <template v-else>
        <!-- Format selector cards -->
        <div class="st-exp-section">
          <p class="st-exp-label">{{ t("选择客户端 / 输出格式") }}</p>
          <div class="st-exp-formats" role="radiogroup" :aria-label="t('选择客户端 / 输出格式')">
            <button
              v-for="opt in exportOptions"
              :key="opt.value"
              type="button"
              role="radio"
              :aria-checked="selectedFormat === opt.value"
              class="st-exp-format-card"
              :class="{ 'is-active': selectedFormat === opt.value, 'is-featured': opt.recommended }"
              @click="selectedFormat = opt.value"
            >
              <div class="flex items-center gap-1.5">
                <Sparkles v-if="opt.recommended" class="h-3.5 w-3.5 shrink-0 text-brand-text" />
                <span class="truncate font-semibold text-ink">{{ opt.label }}</span>
                <span v-if="opt.recommended" class="st-exp-badge">{{ t("推荐") }}</span>
              </div>
              <p class="mt-0.5 truncate text-[11px] text-ink-3">{{ opt.desc }}</p>
            </button>
          </div>
        </div>

        <!-- Rule selection (profile default + export-time custom override) -->
        <div v-if="publicConvertEnabled" class="st-exp-section">
          <div class="flex items-center justify-between gap-2">
            <p class="st-exp-label">{{ t("分流规则（可选）") }}</p>
            <span v-if="profile.ruleConfigUrl && effectiveRuleUrl === profile.ruleConfigUrl" class="text-[11px] text-ink-3">
              {{ t("已沿用分组默认规则") }}
            </span>
          </div>
          <UiSelect
            v-model="selectedRuleMode"
            :options="ruleSelectOptions"
            :aria-label="t('分流规则')"
          />
          <el-input
            v-if="selectedRuleMode === CUSTOM_RULE_VALUE"
            v-model="customRuleUrl"
            class="mono"
            :class="{ 'st-field-invalid': Boolean(customRuleError) }"
            :placeholder="t('输入自定义规则链接，如 https://example.com/rules.ini')"
            spellcheck="false"
          />
          <p v-if="customRuleError" class="st-field-error" role="alert">{{ customRuleError }}</p>
          <p v-else-if="ruleModeActive" class="text-[11px] text-ink-3">
            {{ t("导出链接将通过本站 /sub 套用所选分流规则，并自动进行节点重命名与 Emoji 处理。") }}
          </p>
        </div>

        <!-- Prominent output box -->
        <div class="st-exp-output">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <span class="text-xs font-semibold text-ink">{{ t("订阅链接") }}</span>
              <span class="st-exp-badge">{{ outputBadgeLabel }}</span>
            </div>
            <div class="flex items-center gap-2">
              <button
                v-if="shortUrl"
                type="button"
                class="st-exp-switch-link"
                @click="useShortLink = !useShortLink"
              >
                {{ useShortLink ? t("查看原链接") : t("切回短链") }}
              </button>
              <span class="inline-flex items-center gap-1.5 text-[11px] text-ok">
                <span class="h-1.5 w-1.5 rounded-full bg-ok" aria-hidden="true" />
                {{ t("已就绪 · 可直接导入") }}
              </span>
            </div>
          </div>
          <div class="st-exp-output-row">
            <output class="mono st-exp-output-value">{{ displayUrl }}</output>
            <UiButton
              variant="primary"
              size="sm"
              class="shrink-0"
              @click="copyText(displayUrl, 'exp:active', useShortLink && shortUrl ? t('已复制短链订阅') : t('已复制订阅链接'))"
            >
              <Check v-if="isCopied('exp:active')" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("exp:active") ? t("已复制") : t("复制链接") }}
            </UiButton>
          </div>

          <!-- First-class short link generation bar -->
          <div v-if="shortLinkEnabled" class="st-exp-short-bar">
            <div class="grid flex-1 grid-cols-1 gap-2 sm:grid-cols-2">
              <el-input
                v-model="shortCodeInput"
                maxlength="32"
                class="mono"
                :placeholder="t('自定义短码（可选）')"
                :aria-label="t('自定义短码')"
                spellcheck="false"
              />
              <el-input
                v-model="shortNoteInput"
                maxlength="80"
                :placeholder="t('短链备注（如 手机 / 朋友）')"
                :aria-label="t('短链备注')"
              />
            </div>
            <UiButton
              variant="quiet"
              size="sm"
              class="shrink-0"
              :disabled="Boolean(customRuleError)"
              :loading="creatingShort"
              @click="createShortLink"
            >
              <Scissors class="h-3.5 w-3.5" />
              {{ shortUrl ? t("再生成一个短链") : t("生成短链订阅") }}
            </UiButton>
          </div>
          <p v-if="shortError" class="text-[11.5px] text-danger">{{ shortError }}</p>
        </div>

        <!-- One-click import & QR code (always encodes displayUrl) -->
        <div v-if="importLinks" class="st-exp-quick">
          <div class="min-w-0 flex-1 space-y-2.5">
            <div class="flex items-center gap-1.5">
              <Smartphone class="h-3.5 w-3.5 text-ink-3" />
              <span class="text-xs font-semibold text-ink">{{ t("一键导入客户端") }}</span>
            </div>
            <div class="grid grid-cols-2 gap-2">
              <a :href="importLinks.clash" class="st-exp-import-btn">
                <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                <span>Clash / Verge</span>
              </a>
              <a :href="importLinks.shadowrocket" class="st-exp-import-btn">
                <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                <span>Shadowrocket</span>
              </a>
              <a :href="importLinks.singbox" class="st-exp-import-btn">
                <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                <span>Sing-Box</span>
              </a>
              <a :href="importLinks.open" target="_blank" rel="noopener noreferrer" class="st-exp-import-btn">
                <ExternalLink class="h-3.5 w-3.5 shrink-0" />
                <span>{{ t("浏览器打开") }}</span>
              </a>
            </div>
            <p class="text-[11px] leading-relaxed text-ink-3">
              {{
                useShortLink && shortUrl
                  ? t("当前二维码与一键导入均使用短链订阅，可在「统计与日志」中随时启停或吊销。")
                  : t("一键导入使用当前链接；推荐生成短链订阅，方便隐藏原地址并统计分发数量。")
              }}
            </p>
          </div>

          <div v-if="qrData" class="st-exp-qr-box">
            <svg
              :viewBox="`0 0 ${qrData.size} ${qrData.size}`"
              class="st-exp-qr-svg"
              shape-rendering="crispEdges"
              role="img"
              :aria-label="t('订阅链接二维码')"
            >
              <rect width="100%" height="100%" fill="#ffffff" />
              <path :d="qrData.path" fill="#0b1220" />
            </svg>
            <span class="text-[11px] text-ink-3">{{ t("扫码订阅") }}</span>
          </div>
        </div>
      </template>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-exp-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.st-exp-setup-gate {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 28px 20px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  text-align: center;
}
.st-exp-setup-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-exp-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-exp-label {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 600;
}
.st-exp-formats {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
@media (min-width: 640px) {
  .st-exp-formats {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .st-exp-format-card.is-featured {
    grid-column: span 2;
  }
}
.st-exp-format-card {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  min-width: 0;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  text-align: left;
  font-size: 12.5px;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-exp-format-card:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }
}
.st-exp-format-card.is-active {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 65%, var(--st-bg));
  box-shadow: 0 0 0 1px var(--st-brand-line);
}
.st-exp-badge {
  display: inline-flex;
  flex: none;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
}
.st-exp-switch-link {
  border: 0;
  padding: 0;
  background: transparent;
  color: var(--st-brand-text);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}
.st-exp-output {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border: 1px solid var(--st-brand-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-brand-soft) 32%, var(--st-bg));
}
.st-exp-output-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 8px 7px 11px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
}
.st-exp-output-value {
  min-width: 0;
  flex: 1;
  overflow-wrap: anywhere;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.5;
  user-select: all;
}
.st-exp-short-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding-top: 6px;
  border-top: 1px dashed var(--st-line);
}
.st-exp-quick {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 14px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-exp-import-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 36px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 550;
  text-decoration: none;
  white-space: nowrap;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-exp-import-btn:hover {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
}
.st-exp-qr-box {
  display: flex;
  flex: none;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 8px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: #ffffff;
}
.st-exp-qr-svg {
  width: 112px;
  height: 112px;
  display: block;
}
@media (max-width: 639px) {
  .st-exp-formats {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-exp-output-row {
    flex-direction: column;
    align-items: stretch;
  }
  .st-exp-short-bar {
    flex-direction: column;
    align-items: stretch;
  }
  .st-exp-qr-box {
    width: 100%;
  }
}
</style>
