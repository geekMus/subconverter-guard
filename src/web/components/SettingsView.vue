<script setup lang="ts">
import type { LogStorageStats, RemoteConfigItem, RuntimeSettings } from "@shared/types";
import type { UploadFile } from "element-plus";
import { Camera, Database, Globe, Layers, Link2, MapPin, Palette, Pencil, Plus, RefreshCw, RotateCcw, Tag, Trash2, Zap } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { applyBranding } from "../branding";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatInterval, formatTime } from "../format";
import type { DataTableColumn } from "./ui/dataTable";
import BrandMark from "./ui/BrandMark.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiButton from "./ui/UiButton.vue";

const props = defineProps<{
  version?: string;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openConverters: [];
}>();

const DEFAULT_SETTINGS: RuntimeSettings = {
  rateLimitEnabled: true,
  rateLimitMax: 60,
  rateLimitWindowSec: 60,
  autoBanEnabled: false,
  autoBanThreshold: 120,
  autoBanDurationMin: 60,
  logRetentionDays: 30,
  logMaxRows: 200000,
  subIdRateLimitEnabled: false,
  subIdRateLimitMax: 120,
  subIdRateLimitWindowSec: 60,
  trustProxy: false,
  trustedProxies: "127.0.0.1,::1",
  versionProvider: "",
  brandName: "Subgate",
  brandIcon: "",
  geoMode: "online",
  geoLocalDbPath: "",
  snapshotEnabled: true,
  snapshotRetentionDays: 30,
  snapshotMaxCount: 1000,
  snapshotMaxTotalMb: 200,
  shortLinkEnabled: true,
  shortLinkDefaultTtlDays: 90,
  shortLinkSlidingRenewal: true,
  shortLinkPublicBaseUrl: "",
  shortLinkCreatePerMinute: 10,
  remoteConfigs: [],
};

const GEO_MODE_OPTIONS = [
  { value: "online", label: "在线查询（默认）" },
  { value: "auto", label: "本地优先，在线回退" },
  { value: "local", label: "仅本地数据库" },
  { value: "off", label: "关闭（仅显示缓存）" },
];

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

const VALIDATED_FIELDS = [
  "brandName",
  "brandIcon",
  "rateLimitWindowSec",
  "rateLimitMax",
  "autoBanThreshold",
  "autoBanDurationMin",
  "subIdRateLimitWindowSec",
  "subIdRateLimitMax",
  "trustedProxies",
  "geoMode",
  "geoLocalDbPath",
  "snapshotRetentionDays",
  "snapshotMaxCount",
  "snapshotMaxTotalMb",
  "logRetentionDays",
  "logMaxRows",
  "shortLinkDefaultTtlDays",
  "shortLinkCreatePerMinute",
  "shortLinkPublicBaseUrl",
] as const;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

for (const key of VALIDATED_FIELDS) {
  watch(
    () => form[key],
    () => {
      delete fieldErrors[key];
      if (key === "geoMode") delete fieldErrors.geoLocalDbPath;
      saveError.value = "";
    },
  );
}
watch(
  () => [
    form.trustProxy,
    form.rateLimitEnabled,
    form.autoBanEnabled,
    form.subIdRateLimitEnabled,
    form.snapshotEnabled,
    form.geoMode,
  ],
  () => {
    if (!form.trustProxy) delete fieldErrors.trustedProxies;
    if (!form.rateLimitEnabled) {
      delete fieldErrors.rateLimitWindowSec;
      delete fieldErrors.rateLimitMax;
    }
    if (!form.rateLimitEnabled || !form.autoBanEnabled) {
      delete fieldErrors.autoBanThreshold;
      delete fieldErrors.autoBanDurationMin;
    }
    if (!form.subIdRateLimitEnabled) {
      delete fieldErrors.subIdRateLimitWindowSec;
      delete fieldErrors.subIdRateLimitMax;
    }
    if (!form.snapshotEnabled) {
      delete fieldErrors.snapshotRetentionDays;
      delete fieldErrors.snapshotMaxCount;
      delete fieldErrors.snapshotMaxTotalMb;
    }
    if (form.geoMode !== "local") delete fieldErrors.geoLocalDbPath;
    saveError.value = "";
  },
);

async function focusFirstError() {
  await nextTick();
  const formEl = document.getElementById("settings-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const focusable = target.matches("input, textarea, button")
    ? target
    : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
  focusable?.focus({ preventScroll: true });
}

const logStorage = ref<LogStorageStats | null>(null);
const brandIconProcessing = ref(false);
const brandIconDragging = ref(false);
const brandPreviewName = computed(() => form.brandName.trim() || "Subgate");

function readBlobAsDataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error("读取图片失败"));
    reader.readAsDataURL(blob);
  });
}

function loadImageElement(src: string) {
  return new Promise<HTMLImageElement>((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("无法解析图片"));
    img.src = src;
  });
}

type BrandIconKind = "png" | "jpeg" | "webp" | "gif" | "avif" | "ico" | "svg" | "unknown";

function detectBrandIconKind(bytes: Uint8Array, mime: string): BrandIconKind {
  const startsWith = (sig: number[], offset = 0) =>
    sig.every((value, index) => bytes[offset + index] === value);
  if (startsWith([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return "png";
  if (startsWith([0xff, 0xd8, 0xff])) return "jpeg";
  if (startsWith([0x47, 0x49, 0x46, 0x38])) return "gif";
  if (startsWith([0x52, 0x49, 0x46, 0x46]) && startsWith([0x57, 0x45, 0x42, 0x50], 8)) return "webp";
  if (startsWith([0x00, 0x00, 0x01, 0x00])) return "ico";
  if (bytes.length >= 12 && String.fromCharCode(...bytes.slice(4, 8)) === "ftyp") {
    const brands = [String.fromCharCode(...bytes.slice(8, 12))];
    for (let offset = 16; offset + 4 <= Math.min(bytes.length, 64); offset += 4) {
      brands.push(String.fromCharCode(...bytes.slice(offset, offset + 4)));
    }
    if (brands.includes("avif") || brands.includes("avis")) return "avif";
  }
  const head = new TextDecoder("utf-8", { fatal: false })
    .decode(bytes.slice(0, 512))
    .replace(/^\uFEFF/, "")
    .trimStart();
  if (
    head.startsWith("<svg") ||
    ((head.startsWith("<?xml") || head.startsWith("<!--") || mime === "image/svg+xml") &&
      head.includes("<svg"))
  ) {
    return "svg";
  }
  return "unknown";
}

const BRAND_ICON_MIMES: Record<Exclude<BrandIconKind, "unknown" | "svg">, string> = {
  png: "image/png",
  jpeg: "image/jpeg",
  webp: "image/webp",
  gif: "image/gif",
  avif: "image/avif",
  ico: "image/x-icon",
};

const BRAND_ICON_FORMAT_HINT = "图标仅支持 PNG、JPG、WebP、SVG、ICO、GIF 或 AVIF 图片";

function renderBrandIconPng(img: HTMLImageElement, size: number) {
  if (!img.naturalWidth || !img.naturalHeight) throw new Error("无法解析图片尺寸");
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("浏览器不支持图片处理");
  const scale = Math.max(size / img.naturalWidth, size / img.naturalHeight);
  const width = img.naturalWidth * scale;
  const height = img.naturalHeight * scale;
  ctx.clearRect(0, 0, size, size);
  ctx.drawImage(img, (size - width) / 2, (size - height) / 2, width, height);
  return canvas.toDataURL("image/png");
}

async function processBrandIcon(file: File) {
  if (file.size > 2 * 1024 * 1024) {
    emit("notify", "图标文件不能超过 2 MB", "err");
    return;
  }
  brandIconProcessing.value = true;
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const kind = detectBrandIconKind(bytes, file.type);
    let dataUrl = "";
    if (kind === "svg") {
      dataUrl = await readBlobAsDataUrl(new Blob([bytes], { type: "image/svg+xml" }));
    } else if (kind === "ico") {
      const raw = await readBlobAsDataUrl(new Blob([bytes], { type: "image/x-icon" }));
      try {
        const img = await loadImageElement(raw);
        dataUrl = renderBrandIconPng(img, 128);
      } catch {
        dataUrl = raw;
      }
    } else if (kind !== "unknown") {
      const raw = await readBlobAsDataUrl(new Blob([bytes], { type: BRAND_ICON_MIMES[kind] }));
      const img = await loadImageElement(raw);
      dataUrl = renderBrandIconPng(img, 128);
    } else {
      emit("notify", BRAND_ICON_FORMAT_HINT, "err");
      return;
    }
    if (!/^data:image\/(png|svg\+xml|x-icon);base64,/.test(dataUrl)) {
      throw new Error("不支持的图片格式");
    }
    if (dataUrl.length > 280000) {
      emit("notify", "图标处理后的体积仍然过大，请换一张更简洁的图片", "err");
      return;
    }
    form.brandIcon = dataUrl;
    emit("notify", "图标已更新，保存设置后生效", "ok");
  } catch (err) {
    emit("notify", "图标处理失败：" + (err instanceof Error ? err.message : "未知错误"), "err");
  } finally {
    brandIconProcessing.value = false;
  }
}

async function onBrandIconUploadChange(uploadFile: UploadFile) {
  if (saving.value || brandIconProcessing.value) return;
  const file = uploadFile.raw;
  if (file) await processBrandIcon(file);
}

async function onBrandIconDrop(event: DragEvent) {
  brandIconDragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) await processBrandIcon(file);
}

function resetBrandIcon() {
  form.brandIcon = "";
  emit("notify", "已恢复默认图标，保存设置后生效", "ok");
}

type RemoteConfigRow = RemoteConfigItem & { index: number };

const remoteConfigSearch = ref("");
const remoteConfigColumns: DataTableColumn<RemoteConfigRow>[] = [
  { key: "group", label: "分组", width: 130 },
  { key: "label", label: "名称", minWidth: 240 },
  { key: "url", label: "配置地址", minWidth: 320 },
  { key: "actions", label: "操作", width: 108, align: "right" },
];
const remoteConfigRows = computed<RemoteConfigRow[]>(() => {
  const query = remoteConfigSearch.value.trim().toLowerCase();
  return form.remoteConfigs
    .map((item, index) => ({ group: item.group, label: item.label, url: item.url, index }))
    .filter(
      (row) =>
        !query ||
        row.group.toLowerCase().includes(query) ||
        row.label.toLowerCase().includes(query) ||
        row.url.toLowerCase().includes(query),
    );
});
const remoteEditorOpen = ref(false);
const remoteEditingIndex = ref<number | null>(null);
const remoteForm = reactive({ group: "", label: "", url: "" });
const remoteFormError = ref("");
const pendingRemoteDelete = ref<number | null>(null);
const pendingRemoteDeleteMessage = computed(() => {
  const index = pendingRemoteDelete.value;
  const item = index === null ? null : form.remoteConfigs[index];
  if (!item) return "";
  return `确认删除远程配置「${item.label}」吗？保存设置后该选项将从公开转换页移除。`;
});

watch(
  () => form.remoteConfigs,
  () => {
    delete fieldErrors.remoteConfigs;
    saveError.value = "";
  },
  { deep: true },
);

function openRemoteCreate() {
  remoteEditingIndex.value = null;
  remoteForm.group = form.remoteConfigs[0]?.group.trim() || "自定义";
  remoteForm.label = "";
  remoteForm.url = "";
  remoteFormError.value = "";
  remoteEditorOpen.value = true;
}

function openRemoteEdit(row: RemoteConfigRow) {
  remoteEditingIndex.value = row.index;
  remoteForm.group = row.group;
  remoteForm.label = row.label;
  remoteForm.url = row.url;
  remoteFormError.value = "";
  remoteEditorOpen.value = true;
}

function validateRemoteConfigDraft(): string {
  const group = remoteForm.group.trim();
  const label = remoteForm.label.trim();
  const url = remoteForm.url.trim();
  if (!group) return "分组不能为空";
  if ([...group].length > 40) return "分组最多 40 个字符";
  if (/[\u0000-\u001f\u007f]/.test(group)) return "分组不能包含控制字符";
  if (!label) return "名称不能为空";
  if ([...label].length > 120) return "名称最多 120 个字符";
  if (/[\u0000-\u001f\u007f]/.test(label)) return "名称不能包含控制字符";
  if (!url) return "配置地址不能为空";
  if (url.length > 1024) return "配置地址最多 1024 个字符";
  if (/\s/.test(url)) return "配置地址不能包含空白字符";
  try {
    const parsed = new URL(url);
    if (!["http:", "https:"].includes(parsed.protocol) || !parsed.hostname) {
      return "配置地址需为有效的 http(s) URL";
    }
  } catch {
    return "配置地址需为有效的 http(s) URL";
  }
  return "";
}

function submitRemoteEditor() {
  const error = validateRemoteConfigDraft();
  if (error) {
    remoteFormError.value = error;
    return;
  }
  const next: RemoteConfigItem = {
    group: remoteForm.group.trim(),
    label: remoteForm.label.trim(),
    url: remoteForm.url.trim(),
  };
  const index = remoteEditingIndex.value;
  if (index === null) {
    form.remoteConfigs.push(next);
  } else {
    form.remoteConfigs.splice(index, 1, next);
  }
  remoteEditorOpen.value = false;
  remoteFormError.value = "";
  emit(
    "notify",
    index === null ? "已添加远程配置，保存设置后生效" : "已更新远程配置，保存设置后生效",
    "ok",
  );
}

function requestRemoteDelete(row: RemoteConfigRow) {
  pendingRemoteDelete.value = row.index;
}

function confirmRemoteDelete() {
  const index = pendingRemoteDelete.value;
  if (index === null) return;
  const [removed] = form.remoteConfigs.splice(index, 1);
  pendingRemoteDelete.value = null;
  if (removed) emit("notify", "已删除远程配置，保存设置后生效", "ok");
}

const geoModeValue = computed({
  get: () => form.geoMode,
  set: (value: string) => {
    form.geoMode = value as RuntimeSettings["geoMode"];
  },
});

const versionPreview = computed(() => {
  const version = (props.version || "unknown").trim();
  const provider = form.versionProvider.trim();
  const core = `subgate v${version}`;
  return provider ? `${core} provided by ${provider}` : core;
});

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

async function loadLogStorage() {
  try {
    logStorage.value = await api.logStorage();
  } catch {
    logStorage.value = null;
  }
}

async function loadSettings() {
  loadingSettings.value = true;
  loadError.value = "";
  try {
    const [settings] = await Promise.all([api.getSettings(), loadLogStorage()]);
    commitSettings(settings);
    applyBranding(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    loadError.value = message;
    emit("notify", `加载设置失败：${message}`, "err");
  } finally {
    loadingSettings.value = false;
  }
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function collectSettingsErrors(): Record<string, string> {
  const f = form;
  const errors: Record<string, string> = {};
  if (f.rateLimitEnabled) {
    if (!inRange(f.rateLimitWindowSec, 1, 3600)) errors.rateLimitWindowSec = "统计窗口需为 1–3600 秒";
    if (!inRange(f.rateLimitMax, 1, 100000)) errors.rateLimitMax = "单 IP 请求上限需为 1–100000 的整数";
    if (f.autoBanEnabled) {
      if (!inRange(f.autoBanThreshold, 5, 100000)) errors.autoBanThreshold = "触发限流次数需为 5–100000 的整数";
      if (!inRange(f.autoBanDurationMin, 1, 31536000)) errors.autoBanDurationMin = "封禁时长需为 1–31536000 分钟";
    }
  }
  if (f.subIdRateLimitEnabled) {
    if (!inRange(f.subIdRateLimitWindowSec, 1, 3600)) errors.subIdRateLimitWindowSec = "统计窗口需为 1–3600 秒";
    if (!inRange(f.subIdRateLimitMax, 1, 100000)) errors.subIdRateLimitMax = "单订阅 ID 请求上限需为 1–100000 的整数";
  }
  if (!inRange(f.logRetentionDays, 1, 3650)) errors.logRetentionDays = "日志最长保留天数需为 1–3650 的整数";
  if (!inRange(f.logMaxRows, 1000, 10000000)) errors.logMaxRows = "日志最大保留条数需为 1000–10000000 的整数";
  if (f.trustProxy && !f.trustedProxies.trim()) {
    errors.trustedProxies = "开启信任反向代理时至少填写一个可信代理 IP 或网段";
  }
  if ([...f.brandName.trim()].length > 32) errors.brandName = "站点名称最多 32 个字符";
  if (f.brandIcon && f.brandIcon.length > 300000) errors.brandIcon = "站点图标数据过大，请压缩后再上传";
  if (!["online", "local", "auto", "off"].includes(f.geoMode)) errors.geoMode = "归属地查询模式无效";
  if (f.geoMode === "local" && !f.geoLocalDbPath.trim()) {
    errors.geoLocalDbPath = "「仅本地」模式需要填写本地 IP 数据库路径";
  }
  if (f.snapshotEnabled) {
    if (!inRange(f.snapshotRetentionDays, 1, 3650)) errors.snapshotRetentionDays = "保留天数需为 1–3650 的整数";
    if (!inRange(f.snapshotMaxCount, 1, 100000)) errors.snapshotMaxCount = "最多条数需为 1–100000 的整数";
    if (!inRange(f.snapshotMaxTotalMb, 1, 10240)) errors.snapshotMaxTotalMb = "容量上限需为 1–10240 的整数（MB）";
  }
  if (!inRange(f.shortLinkDefaultTtlDays, 1, 3650)) {
    errors.shortLinkDefaultTtlDays = "默认有效期需为 1–3650 的整数天数";
  }
  if (!inRange(f.shortLinkCreatePerMinute, 1, 1000)) {
    errors.shortLinkCreatePerMinute = "创建频率上限需为 1–1000 的整数";
  }
  const publicBase = f.shortLinkPublicBaseUrl.trim();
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
      errors.shortLinkPublicBaseUrl =
        "公开访问地址需为 http(s)://域名[:端口]，不带路径、查询参数或账号密码（最多 512 字符）";
    }
  }
  return errors;
}

function settingsPayload(): RuntimeSettings {
  const f = form;
  const d = DEFAULT_SETTINGS;
  return {
    ...f,
    rateLimitWindowSec: inRange(f.rateLimitWindowSec, 1, 3600) ? f.rateLimitWindowSec : d.rateLimitWindowSec,
    rateLimitMax: inRange(f.rateLimitMax, 1, 100000) ? f.rateLimitMax : d.rateLimitMax,
    autoBanThreshold: inRange(f.autoBanThreshold, 5, 100000) ? f.autoBanThreshold : d.autoBanThreshold,
    autoBanDurationMin: inRange(f.autoBanDurationMin, 1, 31536000)
      ? f.autoBanDurationMin
      : d.autoBanDurationMin,
    subIdRateLimitWindowSec: inRange(f.subIdRateLimitWindowSec, 1, 3600)
      ? f.subIdRateLimitWindowSec
      : d.subIdRateLimitWindowSec,
    subIdRateLimitMax: inRange(f.subIdRateLimitMax, 1, 100000)
      ? f.subIdRateLimitMax
      : d.subIdRateLimitMax,
    snapshotRetentionDays: inRange(f.snapshotRetentionDays, 1, 3650)
      ? f.snapshotRetentionDays
      : d.snapshotRetentionDays,
    snapshotMaxCount: inRange(f.snapshotMaxCount, 1, 100000) ? f.snapshotMaxCount : d.snapshotMaxCount,
    snapshotMaxTotalMb: inRange(f.snapshotMaxTotalMb, 1, 10240)
      ? f.snapshotMaxTotalMb
      : d.snapshotMaxTotalMb,
    shortLinkDefaultTtlDays: inRange(f.shortLinkDefaultTtlDays, 1, 3650)
      ? f.shortLinkDefaultTtlDays
      : d.shortLinkDefaultTtlDays,
    shortLinkCreatePerMinute: inRange(f.shortLinkCreatePerMinute, 1, 1000)
      ? f.shortLinkCreatePerMinute
      : d.shortLinkCreatePerMinute,
    shortLinkPublicBaseUrl: f.shortLinkPublicBaseUrl.trim(),
    remoteConfigs: f.remoteConfigs.map((item) => ({
      group: item.group.trim(),
      label: item.label.trim(),
      url: item.url.trim(),
    })),
  };
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  const errors = collectSettingsErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await focusFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings(settingsPayload());
    commitSettings(saved);
    applyBranding(saved);
    emit("notify", "设置已保存并立即生效", "ok");
    void loadLogStorage();
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    const field = /远程配置/.test(message)
      ? "remoteConfigs"
      : /代理/.test(message)
        ? "trustedProxies"
      : /公开访问地址/.test(message)
        ? "shortLinkPublicBaseUrl"
        : /短链/.test(message)
          ? "shortLinkDefaultTtlDays"
          : /归属地|数据库路径|IP 数据库/.test(message)
        ? "geoLocalDbPath"
        : /图标/.test(message)
          ? "brandIcon"
          : /站点名称|品牌名称/.test(message)
            ? "brandName"
            : null;
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await focusFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("settings-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !settingsDirty.value) return;
  resetSettings();
  clearFieldErrors();
  saveError.value = "";
  remoteEditorOpen.value = false;
  pendingRemoteDelete.value = null;
  emit("notify", "已放弃未保存的更改", "ok");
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
      hint="保存后立即生效 · 可按 Ctrl/⌘ + S 快速保存"
      compact-hint="保存后立即生效"
      save-label="保存设置"
      @save="save"
      @reset="discardChanges"
    />


    <UiPageLoading v-if="loadingSettings && !loaded" label="正在加载设置..." />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">加载设置失败：{{ loadError }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        重新加载
      </UiButton>
    </div>

    <template v-else>
      <form id="settings-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="`保存设置失败：${saveError}`"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />
        <section id="settings-brand" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Palette class="h-3.5 w-3.5" /></span>
              <h3>站点品牌</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-brand-editor">
              <div class="st-brand-editor-preview" :class="{ 'is-dragging': brandIconDragging }">
                <div class="st-brand-profile">
                  <el-upload
                    class="st-brand-avatar-upload"
                    :auto-upload="false"
                    :show-file-list="false"
                    accept="image/png,image/jpeg,image/webp,image/svg+xml,image/x-icon,image/vnd.microsoft.icon,image/gif,image/avif,.png,.jpg,.jpeg,.webp,.svg,.ico,.gif,.avif"
                    :on-change="onBrandIconUploadChange"
                    :disabled="saving || brandIconProcessing"
                  >
                    <el-button
                      native-type="button"
                      class="st-brand-avatar"
                      :class="{ 'is-processing': brandIconProcessing }"
                      :disabled="saving || brandIconProcessing"
                      :aria-label="form.brandIcon ? '更换站点图标' : '上传站点图标'"
                      title="点击或拖入图片更换图标"
                      @dragover.prevent="brandIconDragging = true"
                      @dragleave.prevent="brandIconDragging = false"
                      @drop.prevent="onBrandIconDrop"
                    >
                      <BrandMark size="2xl" :icon="form.brandIcon" />
                      <span class="st-brand-avatar-mask" aria-hidden="true">
                        <Camera class="h-4 w-4" />
                        <span>{{ brandIconProcessing ? "处理中..." : "更换图标" }}</span>
                      </span>
                    </el-button>
                  </el-upload>
                  <div class="min-w-0">
                    <p class="st-brand-editor-name">{{ brandPreviewName }}</p>
                    <p class="st-hint !mt-0">点击或拖入更换，保存后生效</p>
                    <el-button
                      v-if="form.brandIcon"
                      link
                      type="primary"
                      class="st-brand-avatar-reset"
                      :disabled="saving || brandIconProcessing"
                      @click="resetBrandIcon"
                    >
                      <RotateCcw class="h-3 w-3" />
                      恢复默认图标
                    </el-button>
                  </div>
                </div>
                <p class="st-hint !mb-0">
                  支持 PNG、JPG、WebP、SVG、ICO、GIF、AVIF，建议使用不超过 2 MB 的正方形图片；位图自动压缩为 128×128。
                </p>
                <p v-if="fieldErrors.brandIcon" class="st-field-error" role="alert">{{ fieldErrors.brandIcon }}</p>
              </div>
              <div class="st-brand-editor-controls">
                <div>
                  <label class="st-label">站点名称</label>
                  <el-input
                    v-model="form.brandName"
                    aria-label="站点名称"
                    maxlength="32"
                    placeholder="Subgate"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.brandName) }"
                    :aria-invalid="Boolean(fieldErrors.brandName)"
                  />
                  <p v-if="fieldErrors.brandName" class="st-field-error" role="alert">{{ fieldErrors.brandName }}</p>
                  <p v-else class="st-hint">显示在侧栏、登录页和浏览器标题，留空使用 Subgate。</p>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-shortlink" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Link2 class="h-3.5 w-3.5" /></span>
              <h3>短链</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-settings-block flex items-start justify-between gap-4 rounded-card border border-line bg-soft p-3.5">
              <div>
                <h4 class="st-settings-block-title">启用本站短链</h4>
                <p class="st-settings-block-desc">
                  关闭后公开转换页不可生成短链，/d/&lt;code&gt; 访问返回 404，已有短链记录保留
                </p>
              </div>
              <UiSwitch v-model="form.shortLinkEnabled" label="启用本站短链" />
            </div>
            <div class="mt-3 grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">默认有效期（天）</label>
                <el-input-number
                  v-model="form.shortLinkDefaultTtlDays"
                  aria-label="短链默认有效期（天）"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.shortLinkDefaultTtlDays) }"
                  :aria-invalid="Boolean(fieldErrors.shortLinkDefaultTtlDays)"
                />
                <p v-if="fieldErrors.shortLinkDefaultTtlDays" class="st-field-error" role="alert">
                  {{ fieldErrors.shortLinkDefaultTtlDays }}
                </p>
                <p v-else class="st-hint">
                  默认 90 天（约 3 个月），仅作用于新建短链；每条短链可单独覆盖
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">公开创建频率上限（次/分钟/IP）</label>
                <el-input-number
                  v-model="form.shortLinkCreatePerMinute"
                  aria-label="公开创建短链频率上限（次/分钟/IP）"
                  :min="1"
                  :max="1000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.shortLinkCreatePerMinute) }"
                  :aria-invalid="Boolean(fieldErrors.shortLinkCreatePerMinute)"
                />
                <p v-if="fieldErrors.shortLinkCreatePerMinute" class="st-field-error" role="alert">
                  {{ fieldErrors.shortLinkCreatePerMinute }}
                </p>
                <p v-else class="st-hint">
                  公开转换页生成短链的每 IP 每分钟次数上限；访问短链沿用访问防护限流
                </p>
              </div>
              <div class="sm:col-span-2">
                <label class="st-label">公开访问地址（可选）</label>
                <el-input
                  v-model="form.shortLinkPublicBaseUrl"
                  aria-label="公开访问地址"
                  class="mono"
                  placeholder="https://sub.example.com"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.shortLinkPublicBaseUrl) }"
                  :aria-invalid="Boolean(fieldErrors.shortLinkPublicBaseUrl)"
                />
                <p v-if="fieldErrors.shortLinkPublicBaseUrl" class="st-field-error" role="alert">
                  {{ fieldErrors.shortLinkPublicBaseUrl }}
                </p>
                <p v-else class="st-hint">
                  用于后台复制完整短链，需填写协议、域名和可选端口且不带路径；留空时复制 /d/&lt;code&gt; 相对路径
                </p>
              </div>
            </div>
            <div class="st-settings-block mt-3 flex items-start justify-between gap-4 rounded-card border border-line bg-soft p-3.5">
              <div>
                <h4 class="st-settings-block-title">访问自动续期</h4>
                <p class="st-settings-block-desc">
                  有效访问自动把到期时间顺延为当前时间 + 该短链有效期，例如剩最后 1 天时访问会恢复为 90 天
                </p>
              </div>
              <UiSwitch v-model="form.shortLinkSlidingRenewal" label="访问自动续期" />
            </div>
            <p class="st-hint">
              短链通过 /d/&lt;code&gt; 直接复用本站 /sub 转换、防护、缓存与日志流程，日志会同时记录短码和对应完整链接。
            </p>
          </div>
        </section>

        <section id="settings-remote-configs" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head st-remote-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Globe class="h-3.5 w-3.5" /></span>
              <h3>远程配置</h3>
              <el-tag class="st-pill st-pill--compact">{{ form.remoteConfigs.length }} 项</el-tag>
            </div>
            <div class="st-remote-toolbar">
              <el-input
                v-model="remoteConfigSearch"
                class="st-remote-search"
                placeholder="搜索分组、名称或地址"
                aria-label="搜索远程配置"
                clearable
                @keydown.enter.prevent
              />
              <UiButton type="button" variant="primary" size="sm" @click="openRemoteCreate">
                <Plus class="h-3.5 w-3.5" />
                新增配置
              </UiButton>
            </div>
          </header>
          <div class="st-settings-section-body">
            <p class="st-hint !mt-0">
              公开转换页「远程配置」下拉选项，按分组归并展示；列表第一项作为公开页默认选中项。增删改后点击保存设置生效。
            </p>
            <p v-if="fieldErrors.remoteConfigs" class="st-field-error" role="alert">
              {{ fieldErrors.remoteConfigs }}
            </p>
            <div class="st-remote-table">
              <DataTable
                :columns="remoteConfigColumns"
                :rows="remoteConfigRows"
                :row-key="(row) => row.index"
                label="远程配置列表"
                :empty-text="remoteConfigSearch.trim() ? '没有匹配的远程配置' : '暂无远程配置'"
                :min-rows="5"
                :max-rows="10"
              >
                <template #cell-group="{ row }">
                  <el-tag class="st-pill st-pill--compact">{{ row.group }}</el-tag>
                </template>
                <template #cell-label="{ row }">
                  <div class="flex min-w-0 flex-wrap items-center gap-1.5">
                    <span class="truncate text-[12.5px] font-medium text-ink" :title="row.label">
                      {{ row.label }}
                    </span>
                    <el-tag v-if="row.index === 0" class="st-pill st-pill--compact st-remote-default-tag">
                      默认
                    </el-tag>
                  </div>
                </template>
                <template #cell-url="{ row }">
                  <span class="mono block truncate text-[12px] text-ink-2" :title="row.url">{{ row.url }}</span>
                </template>
                <template #cell-actions="{ row }">
                  <div class="flex items-center justify-end gap-1">
                    <el-button
                      class="st-el-icon-btn h-8 w-8"
                      title="编辑配置"
                      aria-label="编辑配置"
                      @click.stop="openRemoteEdit(row)"
                    >
                      <Pencil class="h-3.5 w-3.5" />
                    </el-button>
                    <el-button
                      class="st-el-icon-btn st-el-icon-btn--danger h-8 w-8"
                      title="删除配置"
                      aria-label="删除配置"
                      @click.stop="requestRemoteDelete(row)"
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                    </el-button>
                  </div>
                </template>
                <template #mobile="{ row }">
                  <div class="min-w-0">
                    <div class="flex min-w-0 flex-wrap items-center gap-1.5">
                      <el-tag class="st-pill st-pill--compact">{{ row.group }}</el-tag>
                      <span class="break-words text-[13px] font-semibold text-ink">{{ row.label }}</span>
                      <el-tag v-if="row.index === 0" class="st-pill st-pill--compact st-remote-default-tag">
                        默认
                      </el-tag>
                    </div>
                    <p class="mono mt-2 break-all text-[11.5px] leading-relaxed text-ink-3">{{ row.url }}</p>
                    <div class="mt-2.5 flex items-center justify-end gap-2 border-t border-line pt-2.5">
                      <UiButton type="button" variant="quiet" size="sm" @click="openRemoteEdit(row)">
                        <Pencil class="h-3.5 w-3.5" />
                        编辑
                      </UiButton>
                      <UiButton type="button" variant="danger-quiet" size="sm" @click="requestRemoteDelete(row)">
                        <Trash2 class="h-3.5 w-3.5" />
                        删除
                      </UiButton>
                    </div>
                  </div>
                </template>
              </DataTable>
            </div>
          </div>
        </section>

        <section id="settings-security" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Zap class="h-3.5 w-3.5" /></span>
              <h3>访问防护</h3>
            </div>
          </header>
          <div class="st-settings-section-body grid grid-cols-1 gap-3 lg:grid-cols-2">
            <div class="st-settings-block rounded-card border border-line bg-soft p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">请求限流</h4>
                  <p class="st-settings-block-desc">限制单个客户端 IP 的请求速率，超出返回 429</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.rateLimitEnabled" label="启用请求限流" />
                </div>
              </div>
              <div v-if="form.rateLimitEnabled" class="mt-3 grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label st-label--required">统计窗口（秒）</label>
                  <el-input-number
                    v-model="form.rateLimitWindowSec"
                    aria-label="统计窗口（秒）"
                    :min="1"
                    :max="3600"
                    :disabled="!form.rateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.rateLimitWindowSec) }"
                    :aria-invalid="Boolean(fieldErrors.rateLimitWindowSec)"
                  />
                  <p v-if="fieldErrors.rateLimitWindowSec" class="st-field-error" role="alert">
                    {{ fieldErrors.rateLimitWindowSec }}
                  </p>
                </div>
                <div>
                  <label class="st-label st-label--required">单 IP 请求上限</label>
                  <el-input-number
                    v-model="form.rateLimitMax"
                    aria-label="单 IP 请求上限"
                    :min="1"
                    :max="100000"
                    :disabled="!form.rateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.rateLimitMax) }"
                    :aria-invalid="Boolean(fieldErrors.rateLimitMax)"
                  />
                  <p v-if="fieldErrors.rateLimitMax" class="st-field-error" role="alert">
                    {{ fieldErrors.rateLimitMax }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-soft p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">自动封禁</h4>
                  <p class="st-settings-block-desc">频繁触发限流后自动临时封禁客户端 IP</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch
                    v-model="form.autoBanEnabled"
                    :disabled="!form.rateLimitEnabled"
                    label="启用自动封禁"
                  />
                </div>
              </div>
              <div v-if="form.rateLimitEnabled && form.autoBanEnabled" class="mt-3 grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label st-label--required">触发限流次数</label>
                  <el-input-number
                    v-model="form.autoBanThreshold"
                    aria-label="触发限流次数"
                    :min="5"
                    :max="100000"
                    :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.autoBanThreshold) }"
                    :aria-invalid="Boolean(fieldErrors.autoBanThreshold)"
                  />
                  <p v-if="fieldErrors.autoBanThreshold" class="st-field-error" role="alert">
                    {{ fieldErrors.autoBanThreshold }}
                  </p>
                </div>
                <div>
                  <label class="st-label st-label--required">封禁时长（分钟）</label>
                  <el-input-number
                    v-model="form.autoBanDurationMin"
                    aria-label="封禁时长（分钟）"
                    :min="1"
                    :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.autoBanDurationMin) }"
                    :aria-invalid="Boolean(fieldErrors.autoBanDurationMin)"
                  />
                  <p v-if="fieldErrors.autoBanDurationMin" class="st-field-error" role="alert">
                    {{ fieldErrors.autoBanDurationMin }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-soft p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">订阅 ID 限流</h4>
                  <p class="st-settings-block-desc">按订阅 ID 单独限制请求速率</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch
                    v-model="form.subIdRateLimitEnabled"
                    label="启用订阅 ID 限流"
                  />
                </div>
              </div>
              <div v-if="form.subIdRateLimitEnabled" class="mt-3 grid grid-cols-2 gap-3">
                <div>
                  <label class="st-label st-label--required">统计窗口（秒）</label>
                  <el-input-number
                    v-model="form.subIdRateLimitWindowSec"
                    aria-label="订阅 ID 统计窗口（秒）"
                    :min="1"
                    :max="3600"
                    :disabled="!form.subIdRateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.subIdRateLimitWindowSec) }"
                    :aria-invalid="Boolean(fieldErrors.subIdRateLimitWindowSec)"
                  />
                  <p v-if="fieldErrors.subIdRateLimitWindowSec" class="st-field-error" role="alert">
                    {{ fieldErrors.subIdRateLimitWindowSec }}
                  </p>
                </div>
                <div>
                  <label class="st-label st-label--required">单订阅 ID 请求上限</label>
                  <el-input-number
                    v-model="form.subIdRateLimitMax"
                    aria-label="单订阅 ID 请求上限"
                    :min="1"
                    :max="100000"
                    :disabled="!form.subIdRateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.subIdRateLimitMax) }"
                    :aria-invalid="Boolean(fieldErrors.subIdRateLimitMax)"
                  />
                  <p v-if="fieldErrors.subIdRateLimitMax" class="st-field-error" role="alert">
                    {{ fieldErrors.subIdRateLimitMax }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-soft p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div>
                  <h4 class="st-settings-block-title">反向代理 IP 透传</h4>
                  <p class="st-settings-block-desc">从可信代理获取真实客户端 IP</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.trustProxy" label="信任反向代理请求头" />
                </div>
              </div>
              <div v-if="form.trustProxy" class="mt-3">
                <label class="st-label st-label--required">可信代理 IP / 网段</label>
                <el-input
                  v-model="form.trustedProxies"
                  aria-label="可信代理 IP / 网段"
                  placeholder="例如 127.0.0.1, 192.168.1.0/24"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.trustedProxies) }"
                  :aria-invalid="Boolean(fieldErrors.trustedProxies)"
                />
                <p v-if="fieldErrors.trustedProxies" class="st-field-error" role="alert">
                  {{ fieldErrors.trustedProxies }}
                </p>
                <p v-else class="st-hint">
                  只信任列表中的反向代理传来的客户端 IP 头，支持单个 IP 或网段（例如 192.168.1.0/24），多个用逗号分隔；没有反向代理时请保持关闭。
                </p>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-version" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--cyan"><Tag class="h-3.5 w-3.5" /></span>
              <h3>公开 /version 标识</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">提供者名称</label>
                <el-input
                  v-model="form.versionProvider"
                  aria-label="提供者名称"
                  maxlength="64"
                  placeholder="例如 mus"
                  class="mono"
                />
                <p class="st-hint">留空则不显示提供者</p>
              </div>
              <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                <p class="text-[11px] tracking-[0.06em] text-ink-3">当前 /version 返回</p>
                <code class="mono mt-1 block break-all text-[12px] text-ink">{{ versionPreview }}</code>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-geo" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><MapPin class="h-3.5 w-3.5" /></span>
              <h3>IP 归属地</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">查询模式</label>
                <UiSelect
                  v-model="geoModeValue"
                  :options="GEO_MODE_OPTIONS"
                  aria-label="IP 归属地查询模式"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.geoMode) }"
                  :aria-invalid="Boolean(fieldErrors.geoMode)"
                />
                <p v-if="fieldErrors.geoMode" class="st-field-error" role="alert">{{ fieldErrors.geoMode }}</p>
              </div>
              <div>
                <label class="st-label" :class="{ 'st-label--required': form.geoMode === 'local' }">本地 IP 数据库路径</label>
                <el-input
                  v-model="form.geoLocalDbPath"
                  aria-label="本地 IP 数据库路径"
                  class="mono"
                  placeholder="/data/GeoLite2-City.mmdb"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.geoLocalDbPath) }"
                  :aria-invalid="Boolean(fieldErrors.geoLocalDbPath)"
                />
                <p v-if="fieldErrors.geoLocalDbPath" class="st-field-error" role="alert">
                  {{ fieldErrors.geoLocalDbPath }}
                </p>
                <p v-else class="st-hint">MaxMind GeoLite2 等 .mmdb 文件（支持 IPv4/IPv6）；仅「仅本地」模式必填</p>
              </div>
            </div>
            <p class="st-hint">
              在线：优先查外部接口；本地优先：先查本地库，未命中再请求外部；仅本地：完全不请求外部；关闭：只显示已有缓存与内网标注。
            </p>
          </div>
        </section>


        <section id="settings-snapshot" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--green"><Layers class="h-3.5 w-3.5" /></span>
              <h3>订阅快照</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="flex items-start justify-between gap-4">
              <div>
                <h4 class="st-settings-block-title">保存订阅快照</h4>
                <p class="st-settings-block-desc">保存可识别的订阅响应原文并解析节点，相同内容自动去重</p>
              </div>
              <div class="flex shrink-0 items-center gap-2.5">
                <UiSwitch v-model="form.snapshotEnabled" label="启用订阅快照" />
              </div>
            </div>
            <div v-if="form.snapshotEnabled" class="mt-3 grid grid-cols-3 gap-2 sm:gap-3">
              <div>
                <label class="st-label st-label--required">保留天数</label>
                <el-input-number
                  v-model="form.snapshotRetentionDays"
                  aria-label="订阅快照保留天数"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.snapshotRetentionDays) }"
                  :aria-invalid="Boolean(fieldErrors.snapshotRetentionDays)"
                />
                <p v-if="fieldErrors.snapshotRetentionDays" class="st-field-error" role="alert">
                  {{ fieldErrors.snapshotRetentionDays }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">最多条数</label>
                <el-input-number
                  v-model="form.snapshotMaxCount"
                  aria-label="订阅快照最多条数"
                  :min="1"
                  :max="100000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.snapshotMaxCount) }"
                  :aria-invalid="Boolean(fieldErrors.snapshotMaxCount)"
                />
                <p v-if="fieldErrors.snapshotMaxCount" class="st-field-error" role="alert">
                  {{ fieldErrors.snapshotMaxCount }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">容量（MB）</label>
                <el-input-number
                  v-model="form.snapshotMaxTotalMb"
                  aria-label="订阅快照容量上限（MB）"
                  :min="1"
                  :max="10240"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.snapshotMaxTotalMb) }"
                  :aria-invalid="Boolean(fieldErrors.snapshotMaxTotalMb)"
                />
                <p v-if="fieldErrors.snapshotMaxTotalMb" class="st-field-error" role="alert">
                  {{ fieldErrors.snapshotMaxTotalMb }}
                </p>
              </div>
            </div>
            <p class="st-hint">
              压缩存储，配置加密密钥后额外加密；单条超过 4 MiB 跳过。可在「订阅」详情中查看和下载。
            </p>
          </div>
        </section>

        <section id="settings-data" class="st-card st-settings-section">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--amber"><Database class="h-3.5 w-3.5" /></span>
              <h3>日志保留</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">日志最长保留天数</label>
                <el-input-number
                  v-model="form.logRetentionDays"
                  aria-label="日志最长保留天数"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.logRetentionDays) }"
                  :aria-invalid="Boolean(fieldErrors.logRetentionDays)"
                />
                <p v-if="fieldErrors.logRetentionDays" class="st-field-error" role="alert">
                  {{ fieldErrors.logRetentionDays }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">日志最大保留条数</label>
                <el-input-number
                  v-model="form.logMaxRows"
                  aria-label="日志最大保留条数"
                  :min="1000"
                  :max="10000000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.logMaxRows) }"
                  :aria-invalid="Boolean(fieldErrors.logMaxRows)"
                />
                <p v-if="fieldErrors.logMaxRows" class="st-field-error" role="alert">
                  {{ fieldErrors.logMaxRows }}
                </p>
              </div>
            </div>
            <div
              v-if="logStorage"
              class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
            >
              <span>当前日志 <strong class="mono text-ink">{{ logStorage.totalLogs.toLocaleString() }}</strong> 条</span>
              <span>最早 <span class="mono text-ink-2">{{ logStorage.oldestTs ? formatTime(logStorage.oldestTs) : "—" }}</span></span>
              <span>最新 <span class="mono text-ink-2">{{ logStorage.newestTs ? formatTime(logStorage.newestTs) : "—" }}</span></span>
              <span>数据库占用 <span class="mono text-ink-2">{{ formatBytes(logStorage.databaseBytes) }}</span></span>
              <span>每 {{ formatInterval(logStorage.cleanupIntervalSec) }}自动清理</span>
              <span v-if="logStorage.expiredLogs + logStorage.overLimitLogs > 0" class="font-medium text-warn">
                待清理 {{ (logStorage.expiredLogs + logStorage.overLimitLogs).toLocaleString() }} 条
              </span>
            </div>
            <p class="st-hint">详细占用与清理见「系统 → 存储与数据」。</p>
          </div>
        </section>

        <section id="settings-converters" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Layers class="h-3.5 w-3.5" /></span>
              <h3>转换器设置</h3>
            </div>
            <UiButton type="button" variant="quiet" size="sm" @click="emit('openConverters')">
              前往转换器
            </UiButton>
          </header>
        </section>
      </form>
    </template>

    <UiDialog
      :open="remoteEditorOpen"
      size="sm"
      :title="remoteEditingIndex === null ? '新增远程配置' : '编辑远程配置'"
      description="填写分组、显示名称和配置地址；保存设置后在公开转换页生效。"
      @update:open="(value) => !value && (remoteEditorOpen = false)"
    >
      <form id="remote-config-editor" class="space-y-3" @submit.prevent="submitRemoteEditor">
        <div>
          <label class="st-label st-label--required" for="remote-config-group">分组</label>
          <el-input
            id="remote-config-group"
            v-model="remoteForm.group"
            maxlength="40"
            placeholder="例如 CM规则"
            autocomplete="off"
          />
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-label">名称</label>
          <el-input
            id="remote-config-label"
            v-model="remoteForm.label"
            maxlength="120"
            placeholder="例如 CM_Online 默认版"
            autocomplete="off"
          />
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-url">配置地址</label>
          <el-input
            id="remote-config-url"
            v-model="remoteForm.url"
            maxlength="1024"
            placeholder="https://example.com/config.ini"
            autocomplete="off"
            spellcheck="false"
          />
        </div>
        <p v-if="remoteFormError" class="st-field-error" role="alert">{{ remoteFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="remoteEditorOpen = false">取消</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitRemoteEditor">
          {{ remoteEditingIndex === null ? "添加配置" : "保存修改" }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingRemoteDelete !== null"
      title="删除远程配置"
      :message="pendingRemoteDeleteMessage"
      confirm-label="删除配置"
      @update:open="(value) => !value && (pendingRemoteDelete = null)"
      @confirm="confirmRemoteDelete"
    />
  </div>
</template>

<style scoped>
.st-brand-editor {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1.15fr);
  gap: 14px;
  align-items: start;
}
.st-brand-editor-preview {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-brand-editor-preview.is-dragging {
  border-color: var(--st-brand-line);
  box-shadow: 0 0 0 2px var(--st-brand-soft);
}
.st-brand-profile {
  display: flex;
  align-items: center;
  gap: 14px;
  min-width: 0;
}
.st-brand-avatar-upload {
  display: inline-flex;
  flex: none;
}
.st-brand-avatar {
  position: relative;
  display: grid;
  flex: none;
  place-items: center;
  width: 72px;
  height: 72px;
  padding: 0;
  overflow: hidden;
  border: 0;
  border-radius: 20px;
  background: var(--st-bg);
  box-shadow:
    0 0 0 1px var(--st-line),
    var(--st-shadow-1);
  cursor: pointer;
  transition:
    box-shadow var(--st-t-fast) var(--st-ease),
    opacity var(--st-t-fast) var(--st-ease);
}
.st-brand-avatar:hover:not(:disabled) {
  box-shadow:
    0 0 0 1px var(--st-brand-line),
    0 0 0 3px var(--st-brand-soft);
}
.st-brand-avatar:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-brand-avatar:disabled {
  cursor: not-allowed;
}
.st-brand-avatar.is-processing {
  cursor: progress;
}
.st-brand-avatar-mask {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  background: color-mix(in srgb, #000 60%, transparent);
  color: #fff;
  font-size: 11px;
  font-weight: 600;
  line-height: 1.2;
  opacity: 0;
  pointer-events: none;
  transition: opacity var(--st-t-fast) var(--st-ease);
}
.st-brand-avatar:hover:not(:disabled) .st-brand-avatar-mask,
.st-brand-avatar:focus-visible .st-brand-avatar-mask,
.st-brand-avatar.is-processing .st-brand-avatar-mask,
.st-brand-editor-preview.is-dragging .st-brand-avatar-mask {
  opacity: 1;
}
.st-brand-editor-preview.is-dragging .st-brand-avatar {
  box-shadow:
    0 0 0 2px var(--st-brand),
    0 0 0 4px var(--st-brand-soft);
}
.st-brand-avatar-reset {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: auto;
  margin-top: 5px;
  margin-left: 0;
  padding: 0;
  border: 0;
  font-weight: inherit;
  white-space: normal;
  border-radius: 4px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
  cursor: pointer;
  transition: color var(--st-t-fast) var(--st-ease);
}
.st-brand-avatar-reset:hover:not(:disabled) {
  color: var(--st-brand-text);
}
.st-brand-avatar-reset:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-brand-avatar-reset:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
.st-brand-editor-name {
  margin: 0;
  overflow: hidden;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-brand-editor-controls {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-remote-head {
  flex-wrap: wrap;
  gap: 10px;
}
.st-remote-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-remote-search {
  width: 240px;
}
.st-remote-table {
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}
.st-remote-default-tag {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
@media (max-width: 1023px) {
  .st-brand-editor {
    grid-template-columns: minmax(0, 1fr);
  }
}
@media (max-width: 639px) {
  .st-remote-toolbar {
    width: 100%;
  }
  .st-remote-search {
    flex: 1 1 150px;
    width: auto;
    min-width: 0;
  }
}
</style>
