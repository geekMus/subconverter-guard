<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggOutputFormat, AggProfileView, RemoteConfigItem } from "@shared/types";
import {
  Check,
  ChevronDown,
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
import { generateQrSvg } from "../qrcode";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";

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
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

const selectedFormat = ref<AggOutputFormat>("auto");
const convertOpen = ref(false);
const convertTarget = ref("auto");
const convertConfigUrl = ref("");
const creatingShort = ref(false);
const shortUrl = ref("");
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

const activeOption = computed(
  () => exportOptions.value.find((opt) => opt.value === selectedFormat.value) ?? exportOptions.value[0]!,
);

const activePath = computed(() => {
  const p = props.profile;
  if (!p) return "";
  return selectedFormat.value === "auto" ? p.link : `${p.link}?target=${selectedFormat.value}`;
});

const activeUrl = computed(() =>
  normalizedBaseUrl.value ? `${normalizedBaseUrl.value}${activePath.value}` : activePath.value,
);

const qrData = computed(() => {
  if (!hasPublicBase.value || !activeUrl.value) return null;
  return generateQrSvg(activeUrl.value);
});

function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]!);
  return btoa(binary);
}

const importLinks = computed(() => {
  if (!hasPublicBase.value || !props.profile) return null;
  const name = props.profile.name;
  const autoUrl = `${normalizedBaseUrl.value}${props.profile.link}`;
  return {
    clash: `clash://install-config?url=${encodeURIComponent(autoUrl)}&name=${encodeURIComponent(name)}`,
    shadowrocket: `sub://${utf8ToBase64(autoUrl)}#${encodeURIComponent(name)}`,
    singbox: `sing-box://import-remote-profile?url=${encodeURIComponent(autoUrl)}#${encodeURIComponent(name)}`,
    open: activeUrl.value,
  };
});

// Advanced conversion via /sub?target=...
const convertTargetOptions = computed(() => [
  { value: "auto", label: t("自动判断客户端（推荐）") },
  { value: "clash", label: "Clash / Mihomo" },
  { value: "singbox", label: "Sing-Box" },
  { value: "mixed", label: t("Shadowrocket（小火箭）/ 混合订阅") },
  { value: "v2ray", label: "V2Ray / v2rayN / v2rayNG" },
  { value: "surge&ver=5", label: "Surge 5 / 6" },
  { value: "loon", label: "Loon" },
  { value: "quanx", label: "Quantumult X" },
]);

const remoteConfigOptions = computed(() => [
  { value: "", label: t("不指定（使用后端默认）") },
  ...props.remoteConfigs.map((item) => ({
    value: item.url,
    label: item.group ? `${item.group} · ${item.label}` : item.label,
  })),
]);

const convertPath = computed(() => {
  const p = props.profile;
  if (!p || !hasPublicBase.value) return "";
  const sourceAggUrl = `${normalizedBaseUrl.value}${p.link}?target=base64`;
  const [target, verPart] = convertTarget.value.split("&ver=");
  const params: Array<[string, string]> = [["target", target || "auto"]];
  if (verPart) params.push(["ver", verPart]);
  params.push(["url", sourceAggUrl]);
  if (convertConfigUrl.value.trim()) params.push(["config", convertConfigUrl.value.trim()]);
  params.push(["emoji", "true"]);
  params.push(["new_name", "true"]);
  return `/sub?${params.map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join("&")}`;
});

const convertFullUrl = computed(() =>
  hasPublicBase.value && convertPath.value ? `${normalizedBaseUrl.value}${convertPath.value}` : "",
);

watch(
  () => [props.open, props.profile?.id] as const,
  ([open]) => {
    if (!open) return;
    selectedFormat.value = "auto";
    convertOpen.value = false;
    convertTarget.value = "auto";
    const defaultCfg = props.remoteConfigs.find((item) => item.isDefault)?.url ?? props.remoteConfigs[0]?.url ?? "";
    convertConfigUrl.value = defaultCfg;
    shortUrl.value = "";
    shortError.value = "";
    clearCopyFeedback();
  },
);

watch([convertTarget, convertConfigUrl], () => {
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

async function createConvertShortLink() {
  if (!props.profile || !convertPath.value || creatingShort.value) return;
  creatingShort.value = true;
  shortError.value = "";
  try {
    const created = await api.createShortLink({
      targetPath: convertPath.value,
      note: `${props.profile.name} (${convertTarget.value})`,
    });
    shortUrl.value = `${normalizedBaseUrl.value}/d/${created.code}`;
    emit("notify", t("短链已生成"), "ok");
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
    :description="t('默认根据客户端 User-Agent 自动返回合适格式，也可指定推荐格式')"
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

      <!-- Prominent output box (aligned with public page .pub-output style) -->
      <div class="st-exp-output">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="text-xs font-semibold text-ink">{{ t("订阅链接") }}</span>
            <span v-if="activeOption.recommended" class="st-exp-badge">{{ t("自动识别") }}</span>
          </div>
          <span class="inline-flex items-center gap-1.5 text-[11px] text-ok">
            <span class="h-1.5 w-1.5 rounded-full bg-ok" aria-hidden="true" />
            {{ t("已就绪 · 可直接导入") }}
          </span>
        </div>
        <div class="st-exp-output-row">
          <output class="mono st-exp-output-value">{{ activeUrl }}</output>
          <UiButton
            variant="primary"
            size="sm"
            class="shrink-0"
            @click="copyText(activeUrl, `exp:${selectedFormat}`, t('已复制订阅链接'))"
          >
            <Check v-if="isCopied(`exp:${selectedFormat}`)" class="h-3.5 w-3.5" />
            <Copy v-else class="h-3.5 w-3.5" />
            {{ isCopied(`exp:${selectedFormat}`) ? t("已复制") : t("复制链接") }}
          </UiButton>
        </div>
      </div>

      <!-- One-click import & QR code (only when publicBaseUrl is configured) -->
      <div v-if="hasPublicBase && importLinks" class="st-exp-quick">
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
            {{ t("一键导入使用自动识别链接，客户端拉取时会按 User-Agent 自动返回匹配格式。") }}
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

      <!-- Optional advanced conversion with rules / short link -->
      <div v-if="hasPublicBase && publicConvertEnabled" class="st-exp-adv">
        <button
          type="button"
          class="st-exp-adv-toggle"
          :aria-expanded="convertOpen"
          @click="convertOpen = !convertOpen"
        >
          <div class="min-w-0 text-left">
            <p class="text-xs font-semibold text-ink">{{ t("搭配规则转换 / 生成短链") }}</p>
            <p class="text-[11px] text-ink-3">{{ t("通过本站 /sub 套用分流规则，并可选隐藏原始地址的短链") }}</p>
          </div>
          <ChevronDown
            class="h-4 w-4 shrink-0 text-ink-3 transition-transform duration-200"
            :class="{ 'rotate-180': convertOpen }"
          />
        </button>

        <UiCollapse :open="convertOpen">
          <div class="st-exp-adv-body">
            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("目标客户端") }}</label>
                <UiSelect
                  v-model="convertTarget"
                  :options="convertTargetOptions"
                  :aria-label="t('目标客户端')"
                />
              </div>
              <div>
                <label class="st-label">{{ t("分流规则") }}</label>
                <UiSelect
                  v-model="convertConfigUrl"
                  :options="remoteConfigOptions"
                  :aria-label="t('分流规则')"
                />
              </div>
            </div>

            <div class="st-exp-output-row">
              <output class="mono st-exp-output-value">{{ convertFullUrl }}</output>
              <UiButton
                variant="quiet"
                size="sm"
                class="shrink-0"
                @click="copyText(convertFullUrl, 'exp:convert', t('已复制转换链接'))"
              >
                <Check v-if="isCopied('exp:convert')" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied("exp:convert") ? t("已复制") : t("复制") }}
              </UiButton>
            </div>

            <div v-if="shortLinkEnabled" class="flex flex-wrap items-center gap-2">
              <UiButton
                variant="quiet"
                size="sm"
                :loading="creatingShort"
                @click="createConvertShortLink"
              >
                <Scissors class="h-3.5 w-3.5" />
                {{ shortUrl ? t("重新生成短链") : t("生成短链") }}
              </UiButton>
              <span v-if="shortError" class="text-[11.5px] text-danger">{{ shortError }}</span>
            </div>

            <div v-if="shortUrl" class="st-exp-output-row">
              <output class="mono st-exp-output-value text-ok">{{ shortUrl }}</output>
              <UiButton
                variant="primary"
                size="sm"
                class="shrink-0"
                @click="copyText(shortUrl, 'exp:short', t('已复制订阅短链'))"
              >
                <Check v-if="isCopied('exp:short')" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied("exp:short") ? t("已复制") : t("复制短链") }}
              </UiButton>
            </div>
          </div>
        </UiCollapse>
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
.st-exp-adv {
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  overflow: hidden;
}
.st-exp-adv-toggle {
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 11px 14px;
  border: 0;
  background: transparent;
  cursor: pointer;
}
.st-exp-adv-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 0 14px 14px;
  border-top: 1px solid var(--st-line);
  padding-top: 12px;
}
@media (max-width: 639px) {
  .st-exp-formats {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-exp-output-row {
    flex-direction: column;
    align-items: stretch;
  }
  .st-exp-qr-box {
    width: 100%;
  }
}
</style>
