<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  DEFAULT_REMOTE_CONFIG_TAG_PALETTE,
  REMOTE_CONFIG_MAX_TAGS,
  REMOTE_CONFIG_TAG_PALETTE_MAX,
  REMOTE_CONFIG_TAG_TEXT_MAX,
  copyRemoteConfigTags,
  normalizeHexColor,
  internalRuleId,
  tagStyle,
} from "@shared/remoteConfig";
import {
  REMOTE_CONFIG_MAX_ITEMS,
  REMOTE_CONFIG_TRANSFER_MAX_ITEMS,
  buildRemoteConfigTransferBundle,
  parseRemoteConfigTransferText,
  remoteConfigTransferFilename,
  type RemoteConfigImportParseErrorCode,
  type RemoteConfigTransferGroup,
  type RemoteConfigTransferItem,
} from "@shared/remoteConfigTransfer";
import type { RemoteConfigItem, RemoteConfigTag, RuleInspection, RuleSummary, RuntimeSettings } from "@shared/types";
import type { UploadFile } from "element-plus";
import {
  ArrowLeft,
  ArrowLeftRight,
  Camera,
  Check,
  ImagePlus,
  CheckCheck,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  ClipboardPaste,
  Download,
  FileJson,
  FolderInput,
  FolderPlus,
  Globe,
  GripVertical,
  Info,
  Layers,
  Link2,
  PackageOpen,
  Palette,
  Pencil,
  Plus,
  Power,
  RefreshCw,
  RotateCcw,
  ScanSearch,
  Search,
  SlidersHorizontal,
  Sparkles,
  Star,
  Tag,
  Trash2,
  TriangleAlert,
  Upload,
  X,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { applyBranding } from "../branding";
import { useDraft } from "../composables/useDraft";
import { moveItemForPreview, useSortableDrag } from "../composables/useSortableDrag";
import { POPUP_OFFSET } from "../popupOffset";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import BrandMark from "./ui/BrandMark.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import RuleInspectReportDialog from "./rule-inspect/RuleInspectReportDialog.vue";
import type { RuleForkPayload } from "./rule-manager/ruleStudio";
import TabPanelTransition from "./ui/TabPanelTransition.vue";
import TagColorPicker from "./ui/TagColorPicker.vue";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiStateSwitch from "./ui/UiStateSwitch.vue";

const props = defineProps<{
  version?: string;
  focusSection?: "" | "shortlink" | "services" | "base-url";
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  focusConsumed: [];
  forkRule: [payload: RuleForkPayload];
}>();

const inspectReport = ref<RuleInspection | null>(null);
const inspectReportOpen = ref(false);
const inspectingConfigKey = ref("");
const lastInspectFork = ref<RuleForkPayload | null>(null);

function inspectConfigKey(entry: { index: number; item: RemoteConfigItem }): string {
  return entry.item.dynamicRuleId ? `rule:${entry.item.dynamicRuleId}` : `url:${entry.index}:${entry.item.url}`;
}

async function inspectRemoteConfig(entry: { index: number; item: RemoteConfigItem }) {
  if (inspectingConfigKey.value) return;
  const key = inspectConfigKey(entry);
  inspectingConfigKey.value = key;
  try {
    if (entry.item.dynamicRuleId) {
      lastInspectFork.value = {
        kind: "rule",
        ruleId: entry.item.dynamicRuleId,
        name: entry.item.label || undefined,
      };
      inspectReport.value = await api.inspectRule({ ruleId: entry.item.dynamicRuleId });
    } else if (entry.item.builtinId) {
      lastInspectFork.value = {
        kind: "builtin",
        builtinId: entry.item.builtinId,
        name: entry.item.label || undefined,
      };
      inspectReport.value = await api.inspectRule({
        url: entry.item.url.trim(),
        name: entry.item.label || undefined,
      });
    } else {
      const url = entry.item.url.trim();
      if (!url) {
        emit("notify", t("该规则配置缺少有效的规则地址"), "err");
        return;
      }
      lastInspectFork.value = {
        kind: "remote",
        url,
        name: entry.item.label || undefined,
      };
      inspectReport.value = await api.inspectRule({
        url,
        name: entry.item.label || undefined,
      });
    }
    inspectReportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    emit("notify", t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    inspectingConfigKey.value = "";
  }
}

function handleInspectFork() {
  const payload = lastInspectFork.value;
  if (!payload) return;
  inspectReportOpen.value = false;
  emit("forkRule", payload);
}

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

const PUBLIC_SERVICE_SWITCHES = [
  "publicPageEnabled",
  "publicConvertEnabled",
  "shortLinkEnabled",
  "publicAggregationEnabled",
] as const;
const moreSettingsOpen = ref(false);
const publicServiceEnabledCount = computed(
  () => PUBLIC_SERVICE_SWITCHES.filter((key) => Boolean(form[key])).length,
);
const publicServiceStatusClass = computed(() => {
  const enabled = publicServiceEnabledCount.value;
  if (enabled === PUBLIC_SERVICE_SWITCHES.length) return "st-pill--ok";
  if (enabled === 0) return "st-pill--danger";
  return "st-pill--warn";
});
let focusSectionTimer: number | null = null;
const baseUrlSpotlight = ref(false);
let spotlightTimer: number | null = null;

const VALIDATED_FIELDS = [
  "brandName",
  "brandIcon",
  "defaultSubscriptionName",
  "shortLinkDefaultTtlDays",
  "shortLinkCreatePerMinute",
  "publicBaseUrl",
  "remoteConfigTagPalette",
] as const;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

for (const key of VALIDATED_FIELDS) {
  watch(
    () => form[key],
    () => {
      delete fieldErrors[key];
      saveError.value = "";
    },
  );
}

watch(
  () => form.remoteConfigs,
  () => {
    delete fieldErrors.remoteConfigs;
    saveError.value = "";
  },
  { deep: true },
);

watch(
  () => form.remoteConfigTagPalette,
  () => {
    delete fieldErrors.remoteConfigTagPalette;
    saveError.value = "";
  },
  { deep: true },
);

function revealDelayMs() {
  return window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ? 0 : 360;
}

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("public-page-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  if (!moreSettingsOpen.value && target.closest("#public-more-settings")) {
    moreSettingsOpen.value = true;
    await nextTick();
    await new Promise<void>((resolve) => window.setTimeout(resolve, revealDelayMs()));
  }
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

function clearFocusSectionTimer() {
  if (focusSectionTimer !== null) {
    window.clearTimeout(focusSectionTimer);
    focusSectionTimer = null;
  }
  if (spotlightTimer !== null) {
    window.clearTimeout(spotlightTimer);
    spotlightTimer = null;
  }
}

function focusRequestedSection() {
  if (!props.focusSection || !loaded.value) return;
  const requested = props.focusSection;
  const targetId =
    requested === "base-url"
      ? "public-base-url-field"
      : requested === "shortlink"
        ? "public-shortlink"
        : requested === "services"
          ? "public-services"
          : "";
  if (targetId) {
    moreSettingsOpen.value = true;
    emit("focusConsumed");
    void nextTick(() => {
      clearFocusSectionTimer();
      focusSectionTimer = window.setTimeout(() => {
        focusSectionTimer = null;
        document
          .getElementById(targetId)
          ?.scrollIntoView({ block: "center", behavior: "smooth" });
        if (requested === "base-url") {
          baseUrlSpotlight.value = true;
          spotlightTimer = window.setTimeout(() => {
            spotlightTimer = null;
            baseUrlSpotlight.value = false;
          }, 2400);
        }
      }, revealDelayMs());
    });
    return;
  }
  emit("focusConsumed");
}

watch(
  [() => props.focusSection, loaded],
  ([section, isLoaded]) => {
    if (section && isLoaded) focusRequestedSection();
  },
  { immediate: true },
);

const brandIconProcessing = ref(false);
const brandIconDragging = ref(false);
const brandPreviewName = computed(() => form.brandName.trim() || "Subgate");

function readBlobAsDataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error(t("图片读取失败")));
    reader.readAsDataURL(blob);
  });
}

function loadImageElement(src: string) {
  return new Promise<HTMLImageElement>((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(t("图片解析失败")));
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

const BRAND_ICON_FORMAT_HINT = computed(() => t("图标仅支持 PNG、JPG、WebP、SVG、ICO、GIF 或 AVIF 图片"));

function renderBrandIconPng(img: HTMLImageElement, size: number) {
  if (!img.naturalWidth || !img.naturalHeight) throw new Error(t("无法读取图片尺寸"));
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error(t("当前浏览器不支持图片处理"));
  const scale = Math.max(size / img.naturalWidth, size / img.naturalHeight);
  const width = img.naturalWidth * scale;
  const height = img.naturalHeight * scale;
  ctx.clearRect(0, 0, size, size);
  ctx.drawImage(img, (size - width) / 2, (size - height) / 2, width, height);
  return canvas.toDataURL("image/png");
}

async function processBrandIcon(file: File) {
  if (file.size > 2 * 1024 * 1024) {
    emit("notify", t("图标文件不能超过 2 MB"), "err");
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
      emit("notify", BRAND_ICON_FORMAT_HINT.value, "err");
      return;
    }
    if (!/^data:image\/(png|svg\+xml|x-icon);base64,/.test(dataUrl)) {
      throw new Error(t("不支持的图片格式"));
    }
    if (dataUrl.length > 280000) {
      emit("notify", t("压缩后图标仍然过大，请换一张更简单的图片"), "err");
      return;
    }
    form.brandIcon = dataUrl;
    emit("notify", t("图标已更新，保存后生效"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("图标处理失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    brandIconProcessing.value = false;
  }
}

async function onBrandIconUploadChange(uploadFile: UploadFile) {
  if (saving.value || brandIconProcessing.value) return;
  const file = uploadFile.raw;
  if (file) await processBrandIcon(file);
}

function onBrandDragLeave(event: DragEvent) {
  const next = event.relatedTarget as Node | null;
  const current = event.currentTarget as HTMLElement | null;
  if (next && current?.contains(next)) return;
  brandIconDragging.value = false;
}

async function onBrandIconDrop(event: DragEvent) {
  brandIconDragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) await processBrandIcon(file);
}

function resetBrandIcon() {
  form.brandIcon = "";
  emit("notify", t("已恢复默认图标，保存后生效"), "ok");
}

const versionPreview = computed(() => {
  const version = (props.version || "unknown").trim();
  const provider = form.versionProvider.trim();
  const core = `subgate v${version}`;
  return provider ? `${core} provided by ${provider}` : core;
});

interface RemoteConfigEntry {
  item: RemoteConfigItem;
  index: number;
}

interface RemoteConfigGroupView {
  name: string;
  entries: RemoteConfigEntry[];
  total: number;
  matched: number;
}

const remoteConfigSearch = ref("");
const searchQuery = computed(() => remoteConfigSearch.value.trim().toLowerCase());
const activeGroupName = ref("");

const allGroups = computed(() => {
  const map = new Map<string, RemoteConfigEntry[]>();
  form.remoteConfigs.forEach((item, index) => {
    const entry = { item, index };
    const existing = map.get(item.group);
    if (existing) existing.push(entry);
    else map.set(item.group, [entry]);
  });
  return [...map.entries()].map(([name, entries]) => ({ name, entries, total: entries.length }));
});

const visibleGroups = computed<RemoteConfigGroupView[]>(() => {
  const query = searchQuery.value;
  const result: RemoteConfigGroupView[] = [];
  for (const group of allGroups.value) {
    if (!query || group.name.toLowerCase().includes(query)) {
      result.push({ ...group, matched: group.total });
      continue;
    }
    const entries = group.entries.filter(
      (entry) =>
        entry.item.label.toLowerCase().includes(query) ||
        entry.item.url.toLowerCase().includes(query) ||
        (entry.item.tags ?? []).some((tag) => tag.text.toLowerCase().includes(query)),
    );
    if (entries.length > 0) result.push({ ...group, entries, matched: entries.length });
  }
  return result;
});

const activeGroup = computed(
  () => visibleGroups.value.find((group) => group.name === activeGroupName.value) ?? visibleGroups.value[0] ?? null,
);
const activeGroupEntries = computed(() => activeGroup.value?.entries ?? []);
const defaultIndex = computed(() => {
  const flagged = form.remoteConfigs.findIndex((item) => item.isDefault);
  if (flagged >= 0) return flagged;
  return form.remoteConfigs.length > 0 ? 0 : -1;
});
const defaultItem = computed(() =>
  defaultIndex.value >= 0 ? (form.remoteConfigs[defaultIndex.value] ?? null) : null,
);

watch(
  visibleGroups,
  (groups) => {
    if (!groups.some((group) => group.name === activeGroupName.value)) {
      activeGroupName.value = groups[0]?.name ?? "";
    }
  },
  { immediate: true },
);

function isDefaultGroup(name: string): boolean {
  return Boolean(defaultItem.value && defaultItem.value.group === name);
}

function groupedItems(): Array<{ name: string; items: RemoteConfigItem[] }> {
  const map = new Map<string, RemoteConfigItem[]>();
  for (const item of form.remoteConfigs) {
    const list = map.get(item.group);
    if (list) list.push(item);
    else map.set(item.group, [item]);
  }
  return [...map.entries()].map(([name, items]) => ({ name, items }));
}

function writeGroupedItems(groups: Array<{ name: string; items: RemoteConfigItem[] }>) {
  form.remoteConfigs = groups
    .filter((group) => group.items.length > 0)
    .flatMap((group) => group.items.map((item) => ({ ...item })));
}

const rcGroupsRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const rcGroupRefs = new Map<string, HTMLElement>();

function setRcGroupRef(name: string, el: unknown) {
  if (el instanceof HTMLElement) rcGroupRefs.set(name, el);
  else rcGroupRefs.delete(name);
}

const canDragRcGroups = computed(() => visibleGroups.value.length > 1);

function reorderGroup(fromName: string, toName: string) {
  const groups = groupedItems();
  const fromIdx = groups.findIndex((group) => group.name === fromName);
  const toIdx = groups.findIndex((group) => group.name === toName);
  if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return;
  const [moved] = groups.splice(fromIdx, 1);
  if (!moved) return;
  groups.splice(toIdx, 0, moved);
  writeGroupedItems(groups);
  emit("notify", t("已调整分组「{name}」顺序，保存后生效", { name: fromName }), "ok");
}

const rcGroupDrag = useSortableDrag({
  getContainer: () => rcGroupsRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const group = visibleGroups.value[visIdx];
    return group ? (rcGroupRefs.get(group.name) ?? null) : null;
  },
  getItemCount: () => visibleGroups.value.length,
  onCommit: (fromVis, toVis) => {
    const fromGroup = visibleGroups.value[fromVis];
    const toGroup = visibleGroups.value[toVis];
    if (!fromGroup || !toGroup || fromGroup.name === toGroup.name) return;
    reorderGroup(fromGroup.name, toGroup.name);
  },
  edgePx: 56,
  maxSpeedPx: 16,
});

const displayedRcGroups = computed(() => {
  const indexed = visibleGroups.value.map((group, visIdx) => ({ group, visIdx }));
  return canDragRcGroups.value
    ? moveItemForPreview(indexed, rcGroupDrag.dragFrom.value, rcGroupDrag.dragTo.value)
    : indexed;
});

function onRcGroupHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDragRcGroups.value) return;
  rcGroupDrag.startDrag(visIdx, event);
}

const rcItemsRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const rcItemRefs = new Map<number, HTMLElement>();

function setRcItemRef(index: number, el: unknown) {
  if (el instanceof HTMLElement) rcItemRefs.set(index, el);
  else rcItemRefs.delete(index);
}

const canDragRcItems = computed(() => activeGroupEntries.value.length > 1);

function reorderConfig(groupName: string, fromGlobalIndex: number, toGlobalIndex: number) {
  const fromRef = form.remoteConfigs[fromGlobalIndex];
  const toRef = form.remoteConfigs[toGlobalIndex];
  if (!fromRef || !toRef) return;
  const groups = groupedItems();
  const group = groups.find((item) => item.name === groupName);
  if (!group) return;
  const fromIdx = group.items.indexOf(fromRef);
  const toIdx = group.items.indexOf(toRef);
  if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return;
  const [moved] = group.items.splice(fromIdx, 1);
  if (!moved) return;
  group.items.splice(toIdx, 0, moved);
  writeGroupedItems(groups);
  emit("notify", t("已调整规则配置顺序，保存后生效"), "ok");
}

const rcItemDrag = useSortableDrag({
  getContainer: () => rcItemsRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const entry = activeGroupEntries.value[visIdx];
    return entry ? (rcItemRefs.get(entry.index) ?? null) : null;
  },
  getItemCount: () => activeGroupEntries.value.length,
  onCommit: (fromVis, toVis) => {
    const groupName = activeGroup.value?.name;
    const fromEntry = activeGroupEntries.value[fromVis];
    const toEntry = activeGroupEntries.value[toVis];
    if (!groupName || !fromEntry || !toEntry || fromEntry.index === toEntry.index) return;
    reorderConfig(groupName, fromEntry.index, toEntry.index);
  },
  edgePx: 64,
  maxSpeedPx: 18,
});

const displayedRcItems = computed(() => {
  const indexed = activeGroupEntries.value.map((entry, visIdx) => ({ entry, visIdx }));
  return canDragRcItems.value
    ? moveItemForPreview(indexed, rcItemDrag.dragFrom.value, rcItemDrag.dragTo.value)
    : indexed;
});

function onRcItemHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDragRcItems.value) return;
  rcItemDrag.startDrag(visIdx, event);
}

watch(
  () => activeGroup.value?.name,
  () => {
    if (rcItemDrag.isDragging.value) rcItemDrag.cancel();
  },
);

function setDefaultConfig(entry: RemoteConfigEntry) {
  if (entry.index === defaultIndex.value) return;
  const target = form.remoteConfigs[entry.index];
  if (!target) return;
  form.remoteConfigs = form.remoteConfigs.map((item, index) => ({
    ...item,
    isDefault: index === entry.index,
  }));
  emit("notify", t("已将「{label}」设为公开页默认配置，保存后生效", { label: target.label }), "ok");
}

function validateGroupName(raw: string): string {
  const group = raw.trim();
  if (!group) return t("请填写分组名称");
  if ([...group].length > 40) return t("分组名称不能超过 40 个字符");
  if (/[\u0000-\u001f\u007f]/.test(group)) return t("分组名称不能包含控制字符");
  return "";
}

function isValidHttpUrl(url: string): boolean {
  try {
    const parsed = new URL(url);
    return ["http:", "https:"].includes(parsed.protocol) && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

function remoteItemError(item: RemoteConfigItem): string {
  const group = item.group.trim();
  const label = item.label.trim();
  const url = item.url.trim();
  const groupError = validateGroupName(group);
  if (groupError) return groupError;
  if (!label) return t("请填写规则配置名称");
  if ([...label].length > 200) return t("规则配置名称不能超过 200 个字符");
  if (/[\u0000-\u001f\u007f]/.test(label)) return t("规则配置名称不能包含控制字符");
  if (!url) return t("请填写规则地址");
  if (url.length > 1024) return t("规则地址不能超过 1024 个字符");
  if (/\s/.test(url)) return t("规则地址中不能包含空格");
  const isManaged = Boolean(item.builtinId || item.dynamicRuleId);
  if (isManaged) {
    if (!internalRuleId(url) && !isValidHttpUrl(url)) {
      return t("规则地址需为有效的 http(s) 链接");
    }
  } else if (internalRuleId(url)) {
    return t("该规则配置由规则管理托管，不能通过导入添加");
  } else if (!isValidHttpUrl(url)) {
    return t("规则地址需为有效的 http(s) 链接");
  }
  const tags = item.tags ?? [];
  if (tags.length > REMOTE_CONFIG_MAX_TAGS) {
    return t("标签最多 {count} 个", { count: REMOTE_CONFIG_MAX_TAGS });
  }
  const seen = new Set<string>();
  for (const tag of tags) {
    const text = tag.text.trim();
    if (!text) return t("标签文字不能为空");
    if ([...text].length > REMOTE_CONFIG_TAG_TEXT_MAX) {
      return t("标签文字不能超过 {count} 个字符", { count: REMOTE_CONFIG_TAG_TEXT_MAX });
    }
    if (/[\u0000-\u001f\u007f]/.test(text)) return t("标签文字不能包含控制字符");
    if (!normalizeHexColor(tag.color)) return t("标签颜色需为 #RRGGBB 格式");
    if (seen.has(text)) return t("标签「{text}」重复", { text });
    seen.add(text);
  }
  return "";
}

type RemoteConfigIssueSeverity = "warning" | "error";

interface RemoteConfigIssue {
  key: "duplicate-url" | "duplicate-label" | "invalid";
  severity: RemoteConfigIssueSeverity;
  badge: string;
  message: string;
}

interface RemoteConfigIssueInfo {
  issues: RemoteConfigIssue[];
  severity: RemoteConfigIssueSeverity;
}

const remoteConfigEntryIssues = computed(() => {
  const urlCounts = new Map<string, number>();
  const labelCounts = new Map<string, number>();
  const groupKey = (value: string) => value.trim();
  for (const item of form.remoteConfigs) {
    const group = groupKey(item.group);
    const url = item.url.trim();
    const label = item.label.trim().toLowerCase();
    if (url) {
      const key = `${group}\u0000${url}`;
      urlCounts.set(key, (urlCounts.get(key) ?? 0) + 1);
    }
    if (label) {
      const key = `${group}\u0000${label}`;
      labelCounts.set(key, (labelCounts.get(key) ?? 0) + 1);
    }
  }
  const map = new Map<number, RemoteConfigIssueInfo>();
  form.remoteConfigs.forEach((item, index) => {
    const issues: RemoteConfigIssue[] = [];
    const error = remoteItemError(item);
    if (error) {
      issues.push({ key: "invalid", severity: "error", badge: t("规则配置异常"), message: error });
    }
    const group = groupKey(item.group);
    const url = item.url.trim();
    const label = item.label.trim().toLowerCase();
    if (url) {
      const count = urlCounts.get(`${group}\u0000${url}`) ?? 1;
      if (count > 1) {
        issues.push({
          key: "duplicate-url",
          severity: "warning",
          badge: t("重复地址"),
          message: t("同分组内存在 {count} 项相同地址，建议合并或删除其中一项。", { count }),
        });
      }
    }
    if (label) {
      const count = labelCounts.get(`${group}\u0000${label}`) ?? 1;
      if (count > 1) {
        issues.push({
          key: "duplicate-label",
          severity: "warning",
          badge: t("同名规则配置"),
          message: t("同分组内存在 {count} 项相同名称，建议修改名称以便区分。", { count }),
        });
      }
    }
    if (issues.length > 0) {
      map.set(index, {
        issues,
        severity: issues.some((issue) => issue.severity === "error") ? "error" : "warning",
      });
    }
  });
  return map;
});

const remoteConfigIssues = computed(() => {
  const groups = new Map<string, { count: number; severity: RemoteConfigIssueSeverity }>();
  let totalItems = 0;
  let duplicateItems = 0;
  let invalidItems = 0;
  remoteConfigEntryIssues.value.forEach((info, index) => {
    const item = form.remoteConfigs[index];
    if (!item) return;
    totalItems += 1;
    if (info.issues.some((issue) => issue.key === "invalid")) invalidItems += 1;
    if (info.issues.some((issue) => issue.key !== "invalid")) duplicateItems += 1;
    const current = groups.get(item.group);
    if (!current) {
      groups.set(item.group, { count: 1, severity: info.severity });
    } else {
      current.count += 1;
      if (info.severity === "error") current.severity = "error";
    }
  });
  return { totalItems, duplicateItems, invalidItems, groups };
});

const remoteConfigIssueSummary = computed(() => {
  const { duplicateItems, invalidItems } = remoteConfigIssues.value;
  if (duplicateItems > 0 && invalidItems > 0) {
    return t(
      "包含 {duplicates} 项重复项与 {invalid} 项校验异常；重复项建议合并或删除，校验异常需修复后才能保存。",
      { duplicates: duplicateItems, invalid: invalidItems },
    );
  }
  if (duplicateItems > 0) {
    return t("同分组内存在相同名称或相同地址的规则配置，建议合并或删除，避免公开页出现重复选项。");
  }
  return t("存在校验未通过的规则配置，修复后才能保存。");
});

const firstIssueGroup = computed(() => {
  for (const group of allGroups.value) {
    if (remoteConfigIssues.value.groups.has(group.name)) return group.name;
  }
  return "";
});

function entryIssues(entry: RemoteConfigEntry): RemoteConfigIssue[] {
  return remoteConfigEntryIssues.value.get(entry.index)?.issues ?? [];
}

function entryIssueSeverity(entry: RemoteConfigEntry): RemoteConfigIssueSeverity | "" {
  return remoteConfigEntryIssues.value.get(entry.index)?.severity ?? "";
}

function groupIssueCount(name: string): number {
  return remoteConfigIssues.value.groups.get(name)?.count ?? 0;
}

function groupIssueSeverity(name: string): RemoteConfigIssueSeverity {
  return remoteConfigIssues.value.groups.get(name)?.severity ?? "warning";
}

function focusFirstIssueGroup() {
  const group = firstIssueGroup.value;
  if (!group) return;
  if (remoteConfigSearch.value) remoteConfigSearch.value = "";
  activeGroupName.value = group;
}

const configDialogOpen = ref(false);
const configDialogMode = ref<"create" | "edit" | "group">("create");
const editingConfigIndex = ref<number | null>(null);
const configForm = reactive({
  group: "",
  label: "",
  url: "",
  tags: [] as RemoteConfigTag[],
  builtinId: "",
  dynamicRuleId: "",
});
const configFormError = ref("");
const defaultTagPalette = [...DEFAULT_REMOTE_CONFIG_TAG_PALETTE];
const presetTagColors = computed(() => {
  const colors = (form.remoteConfigTagPalette ?? [])
    .map((color) => normalizeHexColor(color))
    .filter((color): color is string => Boolean(color));
  return colors.length ? colors : defaultTagPalette;
});
const groupNameOptions = computed(() => allGroups.value.map((group) => group.name));
const configDialogTitle = computed(() => {
  if (configDialogMode.value === "group") return t("新增分组");
  if (configDialogMode.value === "edit") return t("编辑规则配置");
  return t("新增规则配置");
});
const configDialogDescription = computed(() => {
  if (configDialogMode.value === "group") return t("新建分组并添加第一条规则配置，保存后在公开页生效。");
  if (configDialogMode.value === "edit") {
    if (configForm.builtinId || configForm.dynamicRuleId) {
      return t("该规则配置由规则管理托管，可调整分组、名称、标签、排序与默认标记；规则地址由系统生成。");
    }
    return t("修改分组、名称、规则地址或标签，保存后生效。");
  }
  return t("填写所属分组、名称、规则地址和可选标签，保存后在公开页生效。");
});

const TAG_PALETTE_SUGGESTIONS = [
  ...DEFAULT_REMOTE_CONFIG_TAG_PALETTE,
  "#0ea5e9",
  "#f97316",
  "#84cc16",
  "#8b5cf6",
];

const paletteDialogOpen = ref(false);
const paletteError = ref("");

function openPaletteDialog() {
  paletteError.value = "";
  paletteDialogOpen.value = true;
}

function closePaletteDialog() {
  paletteError.value = "";
  paletteDialogOpen.value = false;
}

function addPaletteColor() {
  if (form.remoteConfigTagPalette.length >= REMOTE_CONFIG_TAG_PALETTE_MAX) return;
  paletteError.value = "";
  const used = new Set(form.remoteConfigTagPalette.map((color) => normalizeHexColor(color) ?? color));
  const next =
    TAG_PALETTE_SUGGESTIONS.find((color) => !used.has(color)) ??
    DEFAULT_REMOTE_CONFIG_TAG_PALETTE[form.remoteConfigTagPalette.length % DEFAULT_REMOTE_CONFIG_TAG_PALETTE.length] ??
    "#2563eb";
  form.remoteConfigTagPalette.push(next);
}

function removePaletteColor(index: number) {
  if (form.remoteConfigTagPalette.length <= 1) return;
  paletteError.value = "";
  form.remoteConfigTagPalette.splice(index, 1);
}

function resetPalette() {
  paletteError.value = "";
  form.remoteConfigTagPalette.splice(0, form.remoteConfigTagPalette.length, ...DEFAULT_REMOTE_CONFIG_TAG_PALETTE);
}

function handlePaletteColorInput(index: number, event: Event) {
  const input = event.target as HTMLInputElement;
  const fallback = normalizeHexColor(form.remoteConfigTagPalette[index] ?? "") ?? "#2563eb";
  const normalized = normalizeHexColor(input.value);
  if (!normalized) {
    paletteError.value = t("请选择有效的颜色");
    input.value = fallback;
    return;
  }
  if (form.remoteConfigTagPalette.some((color, i) => i !== index && normalizeHexColor(color) === normalized)) {
    paletteError.value = t("该颜色已在预设色板中");
    input.value = fallback;
    return;
  }
  paletteError.value = "";
  form.remoteConfigTagPalette[index] = normalized;
}

function addConfigTag() {
  if (configForm.tags.length >= REMOTE_CONFIG_MAX_TAGS) return;
  configForm.tags.push({ text: "", color: presetTagColors.value[0] ?? defaultTagPalette[0] ?? "#2563eb" });
}

function removeConfigTag(index: number) {
  configForm.tags.splice(index, 1);
}

function normalizedConfigTags(): RemoteConfigTag[] {
  return configForm.tags
    .map((tag) => ({
      text: tag.text.trim(),
      color: normalizeHexColor(tag.color) ?? tag.color.trim(),
    }))
    .filter((tag) => tag.text.length > 0);
}

function openConfigCreate() {
  configDialogMode.value = "create";
  editingConfigIndex.value = null;
  configForm.group = activeGroup.value?.name ?? allGroups.value[0]?.name ?? "";
  configForm.label = "";
  configForm.url = "";
  configForm.tags = [];
  configForm.builtinId = "";
  configForm.dynamicRuleId = "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function openGroupCreate() {
  configDialogMode.value = "group";
  editingConfigIndex.value = null;
  configForm.group = "";
  configForm.label = "";
  configForm.url = "";
  configForm.tags = [];
  configForm.builtinId = "";
  configForm.dynamicRuleId = "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function openConfigEdit(entry: RemoteConfigEntry) {
  configDialogMode.value = "edit";
  editingConfigIndex.value = entry.index;
  configForm.group = entry.item.group;
  configForm.label = entry.item.label;
  configForm.url = entry.item.url;
  configForm.tags = copyRemoteConfigTags(entry.item.tags);
  configForm.builtinId = entry.item.builtinId ?? "";
  configForm.dynamicRuleId = entry.item.dynamicRuleId ?? "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function validateConfigForm(): string {
  const group = configForm.group.trim();
  const groupError = validateGroupName(group);
  if (groupError) return groupError;
  if (configDialogMode.value === "group" && allGroups.value.some((item) => item.name === group)) {
    return t("这个分组已存在，请直接在该分组内新增规则配置");
  }
  if (configDialogMode.value !== "edit" && form.remoteConfigs.length >= 300) {
    return t("规则配置最多 300 项");
  }
  return remoteItemError({
    group,
    label: configForm.label,
    url: configForm.url,
    tags: normalizedConfigTags(),
    ...(configForm.builtinId ? { builtinId: configForm.builtinId } : {}),
    ...(configForm.dynamicRuleId ? { dynamicRuleId: configForm.dynamicRuleId } : {}),
  });
}

function submitConfigEditor() {
  const error = validateConfigForm();
  if (error) {
    configFormError.value = error;
    return;
  }
  const editingIndex = configDialogMode.value === "edit" ? editingConfigIndex.value : null;
  const wasDefault = editingIndex !== null && editingIndex === defaultIndex.value;
  const next: RemoteConfigItem = {
    group: configForm.group.trim(),
    label: configForm.label.trim(),
    url: configForm.url.trim(),
    tags: normalizedConfigTags(),
    ...(wasDefault ? { isDefault: true } : {}),
    ...(configForm.builtinId ? { builtinId: configForm.builtinId } : {}),
    ...(configForm.dynamicRuleId ? { dynamicRuleId: configForm.dynamicRuleId } : {}),
  };
  if (configDialogMode.value === "edit") {
    const index = editingIndex;
    const removed = index === null ? null : (form.remoteConfigs[index] ?? null);
    if (removed) {
      const groups = groupedItems();
      if (removed.group === next.group) {
        // 同分组编辑保持原位置，避免编辑首项/默认项后默认配置被改变
        for (const group of groups) {
          const position = group.items.indexOf(removed);
          if (position >= 0) {
            group.items[position] = next;
            break;
          }
        }
      } else {
        for (const group of groups) group.items = group.items.filter((item) => item !== removed);
        const targetGroup = groups.find((group) => group.name === next.group);
        if (targetGroup) targetGroup.items.push(next);
        else groups.push({ name: next.group, items: [next] });
      }
      writeGroupedItems(groups);
      activeGroupName.value = next.group;
      emit("notify", t("已更新规则配置「{label}」，保存后生效", { label: next.label }), "ok");
    }
  } else {
    const groups = groupedItems();
    const targetGroup = groups.find((group) => group.name === next.group);
    if (targetGroup) targetGroup.items.push(next);
    else groups.push({ name: next.group, items: [next] });
    writeGroupedItems(groups);
    activeGroupName.value = next.group;
    emit(
      "notify",
      configDialogMode.value === "group"
        ? t("已新增分组「{group}」，保存后生效", { group: next.group })
        : t("已添加规则配置「{label}」，保存后生效", { label: next.label }),
      "ok",
    );
  }
  configDialogOpen.value = false;
  configFormError.value = "";
}

const dynamicRulePickerOpen = ref(false);
const dynamicRulePickerLoading = ref(false);
const dynamicRulePickerError = ref("");
const dynamicRulePickerRules = ref<RuleSummary[]>([]);
const dynamicRulePickerGroup = ref("");
const dynamicRulePickerSelected = ref<string[]>([]);
const dynamicRulePickerQuery = ref("");
const dynamicRuleDefaultGroup = ref("");

const existingDynamicRuleIds = computed(
  () =>
    new Set(
      form.remoteConfigs
        .map((item) => item.dynamicRuleId)
        .filter((id): id is string => Boolean(id)),
    ),
);
const publishedDynamicRules = computed(() =>
  dynamicRulePickerRules.value.filter((rule) => rule.status === "published"),
);
const filteredDynamicRules = computed(() => {
  const query = dynamicRulePickerQuery.value.trim().toLowerCase();
  if (!query) return publishedDynamicRules.value;
  return publishedDynamicRules.value.filter(
    (rule) =>
      rule.name.toLowerCase().includes(query) ||
      rule.description.toLowerCase().includes(query),
  );
});
const dynamicRuleGroupChoices = computed(() => {
  const names = new Set<string>();
  if (dynamicRuleDefaultGroup.value) names.add(dynamicRuleDefaultGroup.value);
  for (const group of allGroups.value) names.add(group.name);
  return [...names];
});
const pickableDynamicRules = computed(() =>
  filteredDynamicRules.value.filter((rule) => !existingDynamicRuleIds.value.has(rule.id)),
);
const allPickableDynamicSelected = computed(
  () =>
    pickableDynamicRules.value.length > 0 &&
    pickableDynamicRules.value.every((rule) => dynamicRulePickerSelected.value.includes(rule.id)),
);

function toggleDynamicRuleSelection(id: string) {
  if (existingDynamicRuleIds.value.has(id)) return;
  const next = new Set(dynamicRulePickerSelected.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  dynamicRulePickerSelected.value = [...next];
}

function toggleAllDynamicRules() {
  if (allPickableDynamicSelected.value) {
    const pickable = new Set(pickableDynamicRules.value.map((rule) => rule.id));
    dynamicRulePickerSelected.value = dynamicRulePickerSelected.value.filter(
      (id) => !pickable.has(id),
    );
    return;
  }
  dynamicRulePickerSelected.value = [
    ...new Set([
      ...dynamicRulePickerSelected.value,
      ...pickableDynamicRules.value.map((rule) => rule.id),
    ]),
  ];
}

async function loadDynamicRulePickerData() {
  dynamicRulePickerLoading.value = true;
  dynamicRulePickerError.value = "";
  try {
    const [ruleRes, sourceRes] = await Promise.all([api.rules(), api.ruleSources()]);
    dynamicRulePickerRules.value = ruleRes.rules ?? [];
    if (sourceRes.defaultGroup) dynamicRuleDefaultGroup.value = sourceRes.defaultGroup;
    if (!dynamicRulePickerGroup.value) dynamicRulePickerGroup.value = dynamicRuleDefaultGroup.value;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    dynamicRulePickerError.value = t("加载规则失败：{reason}", { reason: message });
  } finally {
    dynamicRulePickerLoading.value = false;
  }
}

function openDynamicRulePicker() {
  dynamicRulePickerOpen.value = true;
  dynamicRulePickerQuery.value = "";
  dynamicRulePickerSelected.value = [];
  dynamicRulePickerError.value = "";
  dynamicRulePickerRules.value = [];
  dynamicRulePickerGroup.value = activeGroup.value?.name ?? "";
  void loadDynamicRulePickerData();
}

function closeDynamicRulePicker() {
  dynamicRulePickerOpen.value = false;
  dynamicRulePickerSelected.value = [];
  dynamicRulePickerError.value = "";
}

function submitDynamicRulePick() {
  const group = dynamicRulePickerGroup.value.trim();
  const groupError = validateGroupName(group);
  if (groupError) {
    dynamicRulePickerError.value = groupError;
    return;
  }
  if (!dynamicRulePickerSelected.value.length) {
    dynamicRulePickerError.value = t("请至少选择一条已发布的规则");
    return;
  }
  const picked = dynamicRulePickerSelected.value
    .map((id) =>
      dynamicRulePickerRules.value.find((rule) => rule.id === id && rule.status === "published"),
    )
    .filter((rule): rule is RuleSummary => Boolean(rule));
  if (!picked.length) {
    dynamicRulePickerError.value = t("所选规则不存在或尚未发布");
    return;
  }
  const remaining = REMOTE_CONFIG_MAX_ITEMS - form.remoteConfigs.length;
  if (picked.length > remaining) {
    dynamicRulePickerError.value = t("规则配置最多 {max} 项，当前最多还能添加 {remaining} 项", {
      max: REMOTE_CONFIG_MAX_ITEMS,
      remaining: Math.max(remaining, 0),
    });
    return;
  }
  const existing = new Set(existingDynamicRuleIds.value);
  const additions: RemoteConfigItem[] = [];
  for (const rule of picked) {
    if (existing.has(rule.id)) continue;
    existing.add(rule.id);
    additions.push({
      group,
      label: rule.name,
      url: `/__sg/rules/${rule.id}.ini`,
      tags: [],
      dynamicRuleId: rule.id,
    });
  }
  if (!additions.length) {
    dynamicRulePickerError.value = t("所选规则已在规则配置中");
    return;
  }
  const groups = groupedItems();
  const target = groups.find((item) => item.name === group);
  if (target) target.items.push(...additions);
  else groups.push({ name: group, items: additions });
  writeGroupedItems(groups);
  if (!searchQuery.value) activeGroupName.value = group;
  emit(
    "notify",
    t("已添加 {count} 条规则到规则配置「{group}」，保存后生效", {
      count: additions.length,
      group,
    }),
    "ok",
  );
  closeDynamicRulePicker();
}

const renameDialogOpen = ref(false);
const renameForm = reactive({ original: "", name: "" });
const renameFormError = ref("");

function openRenameGroup(name: string) {
  renameForm.original = name;
  renameForm.name = name;
  renameFormError.value = "";
  renameDialogOpen.value = true;
}

function submitRenameGroup() {
  const nextName = renameForm.name.trim();
  const error = validateGroupName(nextName);
  if (error) {
    renameFormError.value = error;
    return;
  }
  const original = renameForm.original;
  if (nextName !== original && allGroups.value.some((group) => group.name === nextName)) {
    renameFormError.value = t("分组名称已存在，请换一个名称");
    return;
  }
  if (nextName !== original) {
    form.remoteConfigs = form.remoteConfigs.map((item) =>
      item.group === original ? { ...item, group: nextName } : { ...item },
    );
    activeGroupName.value = nextName;
    emit(
      "notify",
      t("已将分组「{original}」重命名为「{name}」，保存后生效", {
        original,
        name: nextName,
      }),
      "ok",
    );
  }
  renameDialogOpen.value = false;
  renameFormError.value = "";
}

type PendingDelete =
  | { kind: "item"; index: number; label: string }
  | { kind: "group"; name: string; count: number; hasDefault: boolean };

const pendingDelete = ref<PendingDelete | null>(null);
const pendingDeleteMessage = computed(() => {
  const target = pendingDelete.value;
  if (!target) return "";
  if (target.kind === "group") {
    const extra =
      target.hasDefault && form.remoteConfigs.length > target.count
        ? t("默认规则配置位于这个分组，删除后会自动使用剩余的第一项作为默认。")
        : "";
    return t("删除分组「{name}」及其中的 {count} 条规则配置？保存后公开页将不再显示这个分组。{extra}", {
      name: target.name,
      count: target.count,
      extra,
    });
  }
  return t("删除规则配置「{label}」？保存后公开页将不再显示这个选项。", {
    label: target.label,
  });
});

function groupHasProtected(name: string): boolean {
  return form.remoteConfigs.some(
    (item) => item.group === name && (Boolean(item.builtinId) || Boolean(item.dynamicRuleId)),
  );
}

function requestDeleteConfig(entry: RemoteConfigEntry) {
  if (entry.item.builtinId || entry.item.dynamicRuleId) {
    emit("notify", t("该规则配置由规则管理托管，请到「规则管理」中移出规则配置"), "err");
    return;
  }
  pendingDelete.value = { kind: "item", index: entry.index, label: entry.item.label };
}

function requestDeleteGroup(name: string) {
  if (groupHasProtected(name)) {
    emit("notify", t("分组内包含由规则管理托管的规则配置，无法删除该分组"), "err");
    return;
  }
  const group = allGroups.value.find((item) => item.name === name);
  if (!group) return;
  pendingDelete.value = {
    kind: "group",
    name,
    count: group.total,
    hasDefault: defaultItem.value?.group === name,
  };
}

function confirmDelete() {
  const target = pendingDelete.value;
  if (!target) return;
  pendingDelete.value = null;
  if (target.kind === "group") {
    form.remoteConfigs = form.remoteConfigs
      .filter(
        (item) =>
          item.group !== target.name || Boolean(item.builtinId) || Boolean(item.dynamicRuleId),
      )
      .map((item) => ({ ...item }));
    emit("notify", t("已删除分组「{name}」，保存后生效", { name: target.name }), "ok");
  } else {
    form.remoteConfigs = form.remoteConfigs
      .filter((_, index) => index !== target.index)
      .map((item) => ({ ...item }));
    emit("notify", t("已删除规则配置，保存后生效"), "ok");
  }
}

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => {
  clearFocusSectionTimer();
  emit("dirtyChange", false, 0);
});

async function loadSettings() {
  loadingSettings.value = true;
  loadError.value = "";
  try {
    const raw = { ...DEFAULT_SETTINGS, ...(await api.getSettings()) };
    const unifiedBase = (raw.publicBaseUrl || raw.shortLinkPublicBaseUrl || "").trim();
    const settings = {
      ...raw,
      publicBaseUrl: unifiedBase,
      shortLinkPublicBaseUrl: unifiedBase,
    };
    commitSettings(settings);
    applyBranding(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    loadError.value = message;
    if (loaded.value) {
      emit("notify", t("加载公开服务配置失败：{reason}", { reason: message }), "err");
    }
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
  if ([...f.brandName.trim()].length > 32) errors.brandName = t("站点名称不能超过 32 个字符");
  if (f.brandIcon && f.brandIcon.length > 300000) errors.brandIcon = t("图标数据过大，请压缩后再上传");
  const nameTemplate = f.defaultSubscriptionName.trim();
  if ([...nameTemplate].length > 200) {
    errors.defaultSubscriptionName = t("默认订阅命名不能超过 200 个字符");
  } else if (nameTemplate.includes("/") || nameTemplate.includes("\\")) {
    errors.defaultSubscriptionName = t("默认订阅命名不能包含路径分隔符");
  } else {
    const rest = nameTemplate
      .replaceAll("{brand}", "")
      .replaceAll("{date}", "")
      .replaceAll("{time}", "");
    if (rest.includes("{") || rest.includes("}")) {
      errors.defaultSubscriptionName = t("默认订阅命名仅支持 {brand}、{date} 与 {time} 占位符");
    }
  }
  if (!inRange(f.shortLinkDefaultTtlDays, 1, 3650)) {
    errors.shortLinkDefaultTtlDays = t("默认有效期需为 1–3650 的整数天数");
  }
  if (!inRange(f.shortLinkCreatePerMinute, 1, 1000)) {
    errors.shortLinkCreatePerMinute = t("创建频率需为 1–1000 的整数");
  }
  const publicBase = f.publicBaseUrl.trim();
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
      errors.publicBaseUrl =
        t("请填写 http(s)://域名[:端口] 格式的地址，不要带路径、参数或账号密码（最多 512 个字符）");
    }
  }
  const palette = f.remoteConfigTagPalette ?? [];
  const normalizedPalette = palette.map((color) => normalizeHexColor(color));
  if (palette.length < 1 || palette.length > REMOTE_CONFIG_TAG_PALETTE_MAX) {
    errors.remoteConfigTagPalette = t("标签预设色板需保留 1–{max} 个颜色", {
      max: REMOTE_CONFIG_TAG_PALETTE_MAX,
    });
  } else if (normalizedPalette.some((color) => !color)) {
    errors.remoteConfigTagPalette = t("标签预设色板包含无效颜色，请使用 #RRGGBB 格式");
  } else if (new Set(normalizedPalette).size !== normalizedPalette.length) {
    errors.remoteConfigTagPalette = t("标签预设色板颜色不能重复");
  }
  if (f.remoteConfigs.length > 300) {
    errors.remoteConfigs = t("规则配置最多 300 项");
  } else {
    for (let index = 0; index < f.remoteConfigs.length; index += 1) {
      const item = f.remoteConfigs[index];
      if (!item) continue;
      const itemError = remoteItemError(item);
      if (itemError) {
        errors.remoteConfigs = t("规则配置第 {index} 项：{error}", {
          index: index + 1,
          error: itemError,
        });
        break;
      }
    }
  }
  return errors;
}

function settingsPayload(): RuntimeSettings {
  const f = form;
  const d = DEFAULT_SETTINGS;
  const publicBase = f.publicBaseUrl.trim();
  return {
    ...f,
    brandName: f.brandName.trim(),
    brandIcon: f.brandIcon,
    defaultSubscriptionName: f.defaultSubscriptionName.trim() || "{brand}-{date}-{time}",
    versionProvider: f.versionProvider.trim(),
    publicBaseUrl: publicBase,
    shortLinkDefaultTtlDays: inRange(f.shortLinkDefaultTtlDays, 1, 3650)
      ? f.shortLinkDefaultTtlDays
      : d.shortLinkDefaultTtlDays,
    shortLinkCreatePerMinute: inRange(f.shortLinkCreatePerMinute, 1, 1000)
      ? f.shortLinkCreatePerMinute
      : d.shortLinkCreatePerMinute,
    shortLinkPublicBaseUrl: publicBase,
    remoteConfigs: f.remoteConfigs.map((item) => ({
      group: item.group.trim(),
      label: item.label.trim(),
      url: item.url.trim(),
      tags: (item.tags ?? []).map((tag) => ({
        text: tag.text.trim(),
        color: normalizeHexColor(tag.color) ?? tag.color.trim(),
      })),
      isDefault: Boolean(item.isDefault),
      ...(item.builtinId ? { builtinId: item.builtinId } : {}),
      ...(item.dynamicRuleId ? { dynamicRuleId: item.dynamicRuleId } : {}),
    })),
    remoteConfigTagPalette: (f.remoteConfigTagPalette ?? d.remoteConfigTagPalette).map(
      (color) => normalizeHexColor(color) ?? color,
    ),
  };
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
    commitSettings(saved);
    applyBranding(saved);
    emit("notify", t("公开服务配置已保存并立即生效"), "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : t("未知错误");
    const field = /规则配置/.test(message)
      ? "remoteConfigs"
      : /色板/.test(message)
        ? "remoteConfigTagPalette"
        : /公开访问地址/.test(message)
        ? "publicBaseUrl"
        : /短链/.test(message)
          ? "shortLinkDefaultTtlDays"
          : /图标/.test(message)
            ? "brandIcon"
            : /站点名称|品牌名称/.test(message)
              ? "brandName"
              : null;
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await scrollToFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("public-page-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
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
  configDialogOpen.value = false;
  paletteDialogOpen.value = false;
  paletteError.value = "";
  renameDialogOpen.value = false;
  pendingDelete.value = null;
  exportDialogOpen.value = false;
  closeImportDialog();
  emit("notify", t("已放弃未保存的更改"), "ok");
}

type ImportConflictMode = "skip" | "overwrite" | "append";
type ImportStep = "pick" | "preview";

interface ImportItemDraft extends RemoteConfigTransferItem {
  key: string;
  selected: boolean;
}

interface ImportGroupDraft {
  key: string;
  sourceGroup: string;
  items: ImportItemDraft[];
  destinationMode: string;
  customDestination: string;
  expanded: boolean;
}

type ImportAction = "unselected" | "invalid" | "new" | "overwrite" | "skip" | "append";

interface ImportPlan {
  actions: Map<string, ImportAction>;
  errors: Map<string, string>;
  selectable: number;
  selected: number;
  imported: number;
  newCount: number;
  overwriteCount: number;
  skipCount: number;
  appendCount: number;
  added: number;
  projected: number;
}

const exportDialogOpen = ref(false);
const exportSelected = ref<number[]>([]);
const exportExpanded = ref<string[]>([]);
const exportSelectedSet = computed(() => new Set(exportSelected.value));
const exportTree = computed(() =>
  allGroups.value
    .map((group) => ({
      name: group.name,
      entries: group.entries.filter(
        (entry) => !entry.item.builtinId && !entry.item.dynamicRuleId && !internalRuleId(entry.item.url),
      ),
    }))
    .filter((group) => group.entries.length > 0),
);
const exportableIndexes = computed(() =>
  exportTree.value.flatMap((group) => group.entries.map((entry) => entry.index)),
);
const exportSelectedGroupCount = computed(() => {
  const selected = exportSelectedSet.value;
  return exportTree.value.filter((group) => group.entries.some((entry) => selected.has(entry.index))).length;
});
const exportSelectionState = computed<"none" | "partial" | "all">(() => {
  const total = exportableIndexes.value.length;
  const selected = exportSelected.value.length;
  if (selected <= 0) return "none";
  if (total > 0 && selected >= total) return "all";
  return "partial";
});
const exportSelectionStateLabel = computed(() => {
  if (exportSelectionState.value === "all") return t("全部已选");
  if (exportSelectionState.value === "partial") return t("部分已选");
  return t("未选择");
});
const exportSelectionPercent = computed(() => {
  const total = exportableIndexes.value.length;
  return total > 0 ? Math.min(100, Math.round((exportSelected.value.length / total) * 100)) : 0;
});

function openExportDialog() {
  if (exportableIndexes.value.length === 0) {
    emit("notify", t("暂无可导出的规则配置"), "err");
    return;
  }
  exportSelected.value = [...exportableIndexes.value];
  exportExpanded.value = [];
  exportDialogOpen.value = true;
}

function exportGroupSelectedCount(group: { entries: RemoteConfigEntry[] }) {
  const selected = exportSelectedSet.value;
  return group.entries.filter((entry) => selected.has(entry.index)).length;
}

function isExportGroupAll(group: { entries: RemoteConfigEntry[] }) {
  return group.entries.length > 0 && exportGroupSelectedCount(group) === group.entries.length;
}

function isExportGroupPartial(group: { entries: RemoteConfigEntry[] }) {
  const count = exportGroupSelectedCount(group);
  return count > 0 && count < group.entries.length;
}

function exportGroupStatusText(group: { entries: RemoteConfigEntry[] }) {
  if (exportGroupSelectedCount(group) === 0) return t("未选择");
  if (isExportGroupAll(group)) return t("全部已选");
  return t("部分已选");
}

function exportGroupTone(index: number) {
  return `tone-${index % 5}`;
}

function exportGroupInitial(name: string) {
  const chars = Array.from(name.trim());
  return chars[0]?.toUpperCase() ?? "·";
}

function toggleExportGroup(group: { entries: RemoteConfigEntry[] }, checked: boolean) {
  const next = new Set(exportSelected.value);
  for (const entry of group.entries) {
    if (checked) next.add(entry.index);
    else next.delete(entry.index);
  }
  exportSelected.value = [...next].sort((a, b) => a - b);
}

function toggleExportItem(index: number, checked: boolean) {
  const next = new Set(exportSelected.value);
  if (checked) next.add(index);
  else next.delete(index);
  exportSelected.value = [...next].sort((a, b) => a - b);
}

function selectAllExport() {
  exportSelected.value = [...exportableIndexes.value];
}

function clearExportSelection() {
  exportSelected.value = [];
}

function toggleExportExpanded(name: string) {
  exportExpanded.value = exportExpanded.value.includes(name)
    ? exportExpanded.value.filter((item) => item !== name)
    : [...exportExpanded.value, name];
}

function expandAllExport() {
  exportExpanded.value = exportTree.value.map((group) => group.name);
}

function collapseAllExport() {
  exportExpanded.value = [];
}

function exportSelectedConfigs() {
  const indexes = exportSelectedSet.value;
  if (indexes.size === 0) return;
  const chosen = form.remoteConfigs
    .filter((_, index) => indexes.has(index))
    .map((item) => ({ ...item, tags: copyRemoteConfigTags(item.tags) }));
  const hasExplicitDefault = chosen.some((item) => item.isDefault);
  if (!hasExplicitDefault && defaultIndex.value >= 0 && indexes.has(defaultIndex.value)) {
    const target = form.remoteConfigs[defaultIndex.value];
    const match = chosen.find(
      (item) =>
        item.group === target?.group && item.url === target?.url && item.label === target?.label,
    );
    if (match) match.isDefault = true;
  }
  const bundle = buildRemoteConfigTransferBundle(chosen);
  const groupCount = bundle.groups.length;
  const itemCount = bundle.groups.reduce((sum, group) => sum + group.items.length, 0);
  if (itemCount === 0) {
    emit("notify", t("请选择要导出的规则配置"), "err");
    return;
  }
  const blob = new Blob([`${JSON.stringify(bundle, null, 2)}\n`], {
    type: "application/json;charset=utf-8",
  });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = remoteConfigTransferFilename();
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  exportDialogOpen.value = false;
  emit("notify", t("已导出 {groups} 组 {items} 项规则配置", { groups: groupCount, items: itemCount }), "ok");
}

const importDialogOpen = ref(false);
const importStep = ref<ImportStep>("pick");
const importSourceMode = ref<"file" | "paste" | "url">("file");
const importPasteText = ref("");
const importUrl = ref("");
const importUrlLoading = ref(false);
const importError = ref("");
const importDragging = ref(false);
const importFileInput = ref<HTMLInputElement | null>(null);
const importGroups = ref<ImportGroupDraft[]>([]);
const importConflictMode = ref<ImportConflictMode>("skip");
const importApplyDefault = ref(true);
const IMPORT_FILE_MAX_BYTES = 4 * 1024 * 1024;

const importDialogDescription = computed(() =>
  importStep.value === "pick"
    ? t("选择 JSON 文件、粘贴导出内容或填写地址，解析后可勾选要导入的分组与规则配置项。")
    : t("勾选要导入的分组与规则配置项，按需映射目标分组；导入会写入当前草稿，点击保存后生效。"),
);

function importParseErrorMessage(code: RemoteConfigImportParseErrorCode) {
  switch (code) {
    case "invalid_json":
      return t("文件内容不是有效的 JSON");
    case "invalid_format":
      return t("导入文件格式不符合规则配置导出格式");
    case "empty":
      return t("导入文件中没有可导入的规则配置");
    case "too_many":
      return t("导入文件包含的规则配置项过多（最多 {count} 项）", {
        count: REMOTE_CONFIG_TRANSFER_MAX_ITEMS,
      });
  }
}

function buildImportDrafts(groups: RemoteConfigTransferGroup[]): ImportGroupDraft[] {
  return groups.map((group, groupIndex) => ({
    key: `import-group-${groupIndex}`,
    sourceGroup: group.name,
    destinationMode: "original",
    customDestination: "",
    expanded: groupIndex === 0,
    items: group.items.map((item, itemIndex) => ({
      key: `import-item-${groupIndex}-${itemIndex}`,
      label: item.label,
      url: item.url,
      tags: copyRemoteConfigTags(item.tags),
      isDefault: item.isDefault,
      ...(item.builtinId ? { builtinId: item.builtinId } : {}),
      ...(item.dynamicRuleId ? { dynamicRuleId: item.dynamicRuleId } : {}),
      selected: true,
    })),
  }));
}

function parseImportText() {
  const text = importPasteText.value.trim();
  if (!text) {
    importError.value = t("请选择文件或粘贴 JSON 内容");
    return;
  }
  const result = parseRemoteConfigTransferText(text);
  if (!result.ok) {
    importError.value = importParseErrorMessage(result.code);
    return;
  }
  importGroups.value = buildImportDrafts(result.groups);
  importConflictMode.value = "skip";
  importApplyDefault.value = true;
  importError.value = "";
  importStep.value = "preview";
}

async function loadImportFile(file: File) {
  importError.value = "";
  if (file.size > IMPORT_FILE_MAX_BYTES) {
    importError.value = t("导入文件不能超过 4 MB");
    return;
  }
  try {
    const text = await file.text();
    importPasteText.value = text;
    parseImportText();
  } catch {
    importError.value = t("读取导入文件失败");
  }
}

async function loadImportFromUrl() {
  if (importUrlLoading.value) return;
  importError.value = "";
  const raw = importUrl.value.trim();
  if (!/^https?:\/\//i.test(raw)) {
    importError.value = t("请填写 http(s) 开头的规则配置地址");
    return;
  }
  importUrlLoading.value = true;
  try {
    const result = await api.fetchRemoteConfigImport(raw);
    importPasteText.value = result.text;
    parseImportText();
  } catch (err) {
    importError.value =
      err instanceof Error ? err.message : t("读取规则配置地址失败");
  } finally {
    importUrlLoading.value = false;
  }
}

function triggerImportFile() {
  importFileInput.value?.click();
}

function onImportFileChange(event: Event) {
  const input = event.target as HTMLInputElement | null;
  const file = input?.files?.[0];
  if (input) input.value = "";
  if (file) void loadImportFile(file);
}

function onImportDragOver(event: DragEvent) {
  if (event.dataTransfer?.types?.includes("Files")) importDragging.value = true;
}

function onImportDrop(event: DragEvent) {
  importDragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) void loadImportFile(file);
}

function setImportSourceMode(mode: "file" | "paste" | "url") {
  if (importSourceMode.value === mode) return;
  importSourceMode.value = mode;
  importError.value = "";
}

function resetImportState() {
  importStep.value = "pick";
  importSourceMode.value = "file";
  importPasteText.value = "";
  importUrl.value = "";
  importUrlLoading.value = false;
  importError.value = "";
  importDragging.value = false;
  importGroups.value = [];
  importConflictMode.value = "skip";
  importApplyDefault.value = true;
}

function openImportDialog() {
  resetImportState();
  importDialogOpen.value = true;
  importFileInput.value = null;
}

function closeImportDialog() {
  resetImportState();
  importDialogOpen.value = false;
}

function backToImportPick() {
  importStep.value = "pick";
  importError.value = "";
  importGroups.value = [];
}

function effectiveImportDestination(group: ImportGroupDraft) {
  if (group.destinationMode === "original") return group.sourceGroup.trim();
  if (group.destinationMode === "new") return group.customDestination.trim();
  if (group.destinationMode.startsWith("existing:")) {
    return group.destinationMode.slice("existing:".length);
  }
  return group.sourceGroup.trim();
}

function importDestinationOptions(group: ImportGroupDraft) {
  const source = group.sourceGroup.trim();
  const options = [
    {
      value: "original",
      label: t("保留原分组「{name}」", { name: source || t("未命名分组") }),
    },
  ];
  for (const existing of allGroups.value) {
    if (existing.name === source) continue;
    options.push({
      value: `existing:${existing.name}`,
      label: t("合并到已有分组「{name}」", { name: existing.name }),
    });
  }
  options.push({ value: "new", label: t("新建或指定分组…") });
  return options;
}

function importDestinationHint(group: ImportGroupDraft) {
  const dest = effectiveImportDestination(group);
  const groupError = validateGroupName(dest);
  if (groupError) return groupError;
  const exists = form.remoteConfigs.some((item) => item.group === dest);
  return exists
    ? t("将合并到已有分组「{name}」", { name: dest })
    : t("将创建新分组「{name}」", { name: dest });
}

function importDestinationValid(group: ImportGroupDraft) {
  return !validateGroupName(effectiveImportDestination(group));
}

function importConflictIndex(dest: string, url: string, items: RemoteConfigItem[] = form.remoteConfigs) {
  const trimmedUrl = url.trim();
  return items.findIndex((item) => item.group === dest && item.url.trim() === trimmedUrl);
}

const importPlan = computed<ImportPlan>(() => {
  const actions = new Map<string, ImportAction>();
  const errors = new Map<string, string>();
  let selectable = 0;
  let selected = 0;
  let imported = 0;
  let newCount = 0;
  let overwriteCount = 0;
  let skipCount = 0;
  let appendCount = 0;
  let added = 0;
  for (const group of importGroups.value) {
    const dest = effectiveImportDestination(group);
    for (const item of group.items) {
      if (item.builtinId || item.dynamicRuleId || internalRuleId(item.url)) {
        actions.set(item.key, "invalid");
        errors.set(item.key, t("该规则配置由规则管理托管，不能通过导入添加"));
        continue;
      }
      const error = remoteItemError({
        group: dest,
        label: item.label,
        url: item.url,
        tags: item.tags,
        isDefault: item.isDefault,
      });
      if (error) {
        actions.set(item.key, "invalid");
        errors.set(item.key, error);
        continue;
      }
      selectable += 1;
      if (!item.selected) {
        actions.set(item.key, "unselected");
        continue;
      }
      selected += 1;
      const conflict = importConflictIndex(dest, item.url);
      if (conflict >= 0) {
        if (importConflictMode.value === "skip") {
          actions.set(item.key, "skip");
          skipCount += 1;
          continue;
        }
        if (importConflictMode.value === "overwrite") {
          actions.set(item.key, "overwrite");
          overwriteCount += 1;
          imported += 1;
          continue;
        }
        actions.set(item.key, "append");
        appendCount += 1;
        imported += 1;
        added += 1;
        continue;
      }
      actions.set(item.key, "new");
      newCount += 1;
      imported += 1;
      added += 1;
    }
  }
  return {
    actions,
    errors,
    selectable,
    selected,
    imported,
    newCount,
    overwriteCount,
    skipCount,
    appendCount,
    added,
    projected: form.remoteConfigs.length + added,
  };
});

function importItemError(item: ImportItemDraft) {
  return importPlan.value.errors.get(item.key) ?? "";
}

function importItemAction(item: ImportItemDraft) {
  return importPlan.value.actions.get(item.key) ?? "unselected";
}

function importGroupSelectableItems(group: ImportGroupDraft) {
  return group.items.filter((item) => !importPlan.value.errors.has(item.key));
}

function importGroupSelectedCount(group: ImportGroupDraft) {
  return importGroupSelectableItems(group).filter((item) => item.selected).length;
}

function isImportGroupAll(group: ImportGroupDraft) {
  const items = importGroupSelectableItems(group);
  return items.length > 0 && items.every((item) => item.selected);
}

function isImportGroupPartial(group: ImportGroupDraft) {
  const items = importGroupSelectableItems(group);
  const count = items.filter((item) => item.selected).length;
  return count > 0 && count < items.length;
}

function toggleImportGroup(group: ImportGroupDraft, checked: boolean) {
  for (const item of importGroupSelectableItems(group)) item.selected = checked;
}

function toggleImportItem(item: ImportItemDraft, checked: boolean) {
  item.selected = checked;
}

function selectAllImport() {
  for (const group of importGroups.value) {
    for (const item of importGroupSelectableItems(group)) item.selected = true;
  }
}

function clearImportSelection() {
  for (const group of importGroups.value) {
    for (const item of group.items) item.selected = false;
  }
}

function expandAllImport() {
  for (const group of importGroups.value) group.expanded = true;
}

function collapseAllImport() {
  for (const group of importGroups.value) group.expanded = false;
}

function importActionLabel(action: ImportAction) {
  switch (action) {
    case "new":
      return t("新增");
    case "overwrite":
      return t("覆盖已有项");
    case "skip":
      return t("跳过已有项");
    case "append":
      return t("追加重复项");
    case "invalid":
      return t("不可导入");
    default:
      return "";
  }
}

function importActionClass(action: ImportAction) {
  switch (action) {
    case "new":
      return "is-new";
    case "overwrite":
      return "is-overwrite";
    case "append":
      return "is-append";
    case "invalid":
      return "is-invalid";
    case "skip":
      return "is-skip";
    default:
      return "";
  }
}

function applyImport() {
  const plan = importPlan.value;
  if (plan.imported <= 0) {
    emit("notify", t("请至少选择一个可导入的规则配置项"), "err");
    return;
  }
  if (plan.projected > REMOTE_CONFIG_MAX_ITEMS) {
    emit("notify", t("导入后将超过最多 {count} 项，请减少选中项或使用跳过/覆盖", {
      count: REMOTE_CONFIG_MAX_ITEMS,
    }), "err");
    return;
  }
  let merged: RemoteConfigItem[] = form.remoteConfigs.map((item) => ({
    ...item,
    tags: copyRemoteConfigTags(item.tags),
  }));
  const importedTargets: RemoteConfigItem[] = [];
  const touchedGroups: string[] = [];
  let importedCount = 0;
  for (const group of importGroups.value) {
    const dest = effectiveImportDestination(group);
    for (const item of group.items) {
      const action = plan.actions.get(item.key);
      if (action !== "new" && action !== "overwrite" && action !== "append") continue;
      const tags = copyRemoteConfigTags(item.tags).map((tag) => ({
        text: tag.text.trim(),
        color: normalizeHexColor(tag.color) ?? tag.color.trim(),
      }));
      if (!touchedGroups.includes(dest)) touchedGroups.push(dest);
      if (action === "overwrite") {
        const index = importConflictIndex(dest, item.url, merged);
        if (index >= 0) {
          const existing = merged[index]!;
          const next: RemoteConfigItem = {
            group: dest,
            label: item.label.trim(),
            url: item.url.trim(),
            tags,
            isDefault: importApplyDefault.value ? item.isDefault : existing.isDefault,
          };
          merged[index] = next;
          importedTargets.push(next);
          importedCount += 1;
          continue;
        }
      }
      const next: RemoteConfigItem = {
        group: dest,
        label: item.label.trim(),
        url: item.url.trim(),
        tags,
        isDefault: importApplyDefault.value ? item.isDefault : false,
      };
      merged.push(next);
      importedTargets.push(next);
      importedCount += 1;
    }
  }
  if (importApplyDefault.value) {
    const defaultTarget = importedTargets.find((item) => item.isDefault && merged.includes(item));
    if (defaultTarget) {
      merged = merged.map((item) => ({ ...item, isDefault: item === defaultTarget }));
    }
  }
  form.remoteConfigs = merged;
  if (touchedGroups.length > 0) activeGroupName.value = touchedGroups[0]!;
  const skipped = plan.skipCount;
  closeImportDialog();
  emit(
    "notify",
    skipped > 0
      ? t("已导入 {count} 项规则配置，跳过 {skipped} 项，保存后生效", {
          count: importedCount,
          skipped,
        })
      : t("已导入 {count} 项规则配置，保存后生效", { count: importedCount }),
    "ok",
  );
}
onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page st-public-page">
    <DraftSaveBar
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('保存后立即生效，支持 Ctrl/⌘ + S 快捷保存')"
      :compact-hint="t('保存后立即生效')"
      :save-label="t('保存配置')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loadingSettings && !loaded" :label="t('正在加载公开服务配置...')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("加载公开服务配置失败：{error}", { error: loadError }) }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("重新加载") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="public-page-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('保存公开服务配置失败：{error}', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="public-brand" class="st-card st-settings-section st-public-section lg:col-span-2">
          <header class="st-settings-section-head st-public-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Palette class="h-3.5 w-3.5" /></span>
              <div class="st-public-section-heading">
                <h3>{{ t("站点品牌") }}</h3>
                <p>{{ t("自定义站点图标与展示名称，保存后同步到各页面与浏览器标题。") }}</p>
              </div>
            </div>
          </header>
          <div class="st-settings-section-body st-public-section-body">
            <div class="st-brand-editor">
              <div
                class="st-brand-editor-preview"
                :class="{ 'is-dragging': brandIconDragging }"
                @dragover.prevent="brandIconDragging = true"
                @dragleave.prevent="onBrandDragLeave"
                @drop.prevent="onBrandIconDrop"
              >
                <div class="st-brand-panel-head">
                  <p class="st-brand-panel-title">{{ t("图标与名称预览") }}</p>
                  <span class="st-brand-panel-badge">
                    <span class="st-brand-panel-dot" aria-hidden="true"></span>
                    {{ t("实时预览") }}
                  </span>
                </div>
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
                      :aria-label="form.brandIcon ? t('更换站点图标') : t('上传站点图标')"
                      :title="t('点击或拖入图片更换图标')"
                    >
                      <BrandMark size="2xl" :icon="form.brandIcon" />
                      <span class="st-brand-avatar-mask" aria-hidden="true">
                        <Camera class="h-4 w-4" />
                        <span>{{ brandIconProcessing ? t("处理中...") : t("更换图标") }}</span>
                      </span>
                    </el-button>
                  </el-upload>
                  <div class="min-w-0">
                    <p class="st-brand-editor-name">{{ brandPreviewName }}</p>
                    <p class="st-hint !mt-0">{{ t("点击或拖入图片替换，保存后生效") }}</p>
                    <el-button
                      v-if="form.brandIcon"
                      link
                      type="primary"
                      class="st-brand-avatar-reset"
                      :disabled="saving || brandIconProcessing"
                      @click="resetBrandIcon"
                    >
                      <RotateCcw class="h-3 w-3" />
                      {{ t("恢复默认图标") }}
                    </el-button>
                  </div>
                </div>
                <div class="st-brand-dropzone" :class="{ 'is-active': brandIconDragging }">
                  <ImagePlus class="h-4 w-4" aria-hidden="true" />
                  <span>{{ t("拖入图片到此处即可替换图标") }}</span>
                </div>
                <p class="st-brand-spec">
                  {{ t("支持 PNG、JPG、WebP、SVG、ICO、GIF、AVIF，建议上传 2 MB 以内的正方形图片，位图会自动压缩到 128×128。") }}
                </p>
                <p v-if="fieldErrors.brandIcon" class="st-field-error" role="alert">{{ fieldErrors.brandIcon }}</p>
              </div>
              <div class="st-brand-editor-controls">
                <div class="st-brand-field">
                  <label class="st-label">{{ t("站点名称") }}</label>
                  <el-input
                    v-model="form.brandName"
                    :aria-label="t('站点名称')"
                    maxlength="32"
                    placeholder="Subgate"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.brandName) }"
                    :aria-invalid="Boolean(fieldErrors.brandName)"
                  />
                  <p v-if="fieldErrors.brandName" class="st-field-error" role="alert">{{ fieldErrors.brandName }}</p>
                  <p v-else class="st-hint">{{ t("显示在公开页、后台侧栏、登录页与浏览器标题，留空使用 Subgate。") }}</p>
                </div>
                <div class="st-brand-field">
                  <label class="st-label">{{ t("默认订阅命名") }}</label>
                  <el-input
                    v-model="form.defaultSubscriptionName"
                    :aria-label="t('默认订阅命名')"
                    maxlength="200"
                    placeholder="{brand}-{date}-{time}"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.defaultSubscriptionName) }"
                    :aria-invalid="Boolean(fieldErrors.defaultSubscriptionName)"
                  />
                  <p v-if="fieldErrors.defaultSubscriptionName" class="st-field-error" role="alert">
                    {{ fieldErrors.defaultSubscriptionName }}
                  </p>
                  <p v-else class="st-hint">
                    {{ t("支持 {brand}、{date} 与 {time} 占位符，按 Asia/Shanghai 实时生成；留空使用 {brand}-{date}-{time}。") }}
                  </p>
                </div>
                <div class="st-brand-scope">
                  <p class="st-brand-scope-title">{{ t("生效范围") }}</p>
                  <ul class="st-brand-scope-list">
                    <li>{{ t("公开页") }}</li>
                    <li>{{ t("后台侧栏") }}</li>
                    <li>{{ t("登录页") }}</li>
                    <li>{{ t("浏览器标题") }}</li>
                  </ul>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section id="public-remote-configs" class="st-card st-settings-section st-public-section lg:col-span-2">
          <header class="st-settings-section-head st-public-section-head st-remote-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Globe class="h-3.5 w-3.5" /></span>
              <div class="st-public-section-heading">
                <div class="st-public-section-title-row">
                  <h3>{{ t("规则配置") }}</h3>
                  <el-tag class="st-pill st-pill--compact">{{ t("{groups} 组 · {items} 项", { groups: allGroups.length, items: form.remoteConfigs.length }) }}</el-tag>
                  <span
                    v-if="remoteConfigIssues.totalItems > 0"
                    class="st-rc-issue-pill"
                    :class="{ 'is-error': remoteConfigIssues.invalidItems > 0 }"
                  >
                    <TriangleAlert class="h-3 w-3" aria-hidden="true" />
                    {{ t("{count} 项需处理", { count: remoteConfigIssues.totalItems }) }}
                  </span>
                </div>
                <p>{{ t("管理公开页可选的规则配置，按分组展示并默认选中指定项。") }}</p>
              </div>
            </div>
            <div class="st-remote-toolbar">
              <el-input
                v-model="remoteConfigSearch"
                class="st-remote-search"
                :placeholder="t('搜索分组或名称')"
                :aria-label="t('搜索规则配置')"
                clearable
                :prefix-icon="Search"
                @keydown.enter.prevent
              />
              <UiButton type="button" variant="quiet" size="sm" :title="t('批量导入规则配置')" :aria-label="t('批量导入规则配置')" @click="openImportDialog">
                <Upload class="h-3.5 w-3.5" />
                {{ t("批量导入") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" :title="t('批量导出规则配置')" :aria-label="t('批量导出规则配置')" @click="openExportDialog">
                <Download class="h-3.5 w-3.5" />
                {{ t("批量导出") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" :title="t('从规则库添加')" :aria-label="t('从规则库添加')" @click="openDynamicRulePicker">
                <Sparkles class="h-3.5 w-3.5" />
                {{ t("从规则库添加") }}
              </UiButton>
              <UiButton type="button" variant="primary" size="sm" @click="openGroupCreate">
                <FolderPlus class="h-3.5 w-3.5" />
                {{ t("新增分组") }}
              </UiButton>
            </div>
          </header>
          <div class="st-settings-section-body st-public-section-body st-rc-body">
            <p v-if="fieldErrors.remoteConfigs" class="st-field-error" role="alert">
              {{ fieldErrors.remoteConfigs }}
            </p>
            <p v-if="fieldErrors.remoteConfigTagPalette" class="st-field-error" role="alert">
              {{ fieldErrors.remoteConfigTagPalette }}
            </p>
            <div v-if="defaultItem" class="st-rc-default-banner">
              <span class="st-rc-default-icon" aria-hidden="true"><Star class="h-3.5 w-3.5" /></span>
              <span class="st-rc-default-caption">{{ t("默认选中") }}</span>
              <el-tag class="st-pill st-pill--compact" :title="defaultItem.group">{{ defaultItem.group }}</el-tag>
              <span class="st-rc-default-label" :title="defaultItem.label">{{ defaultItem.label }}</span>
            </div>

            <div
              v-if="remoteConfigIssues.totalItems > 0"
              class="st-rc-issue-banner"
              :class="{ 'is-error': remoteConfigIssues.invalidItems > 0 }"
              :role="remoteConfigIssues.invalidItems > 0 ? 'alert' : 'status'"
            >
              <span class="st-rc-issue-banner-icon" aria-hidden="true">
                <TriangleAlert class="h-4 w-4" />
              </span>
              <div class="st-rc-issue-banner-copy">
                <p class="st-rc-issue-banner-title">
                  {{ t("发现 {count} 项规则配置需要处理", { count: remoteConfigIssues.totalItems }) }}
                </p>
                <p class="st-rc-issue-banner-desc">{{ remoteConfigIssueSummary }}</p>
              </div>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="st-rc-issue-banner-action"
                @click="focusFirstIssueGroup"
              >
                {{ t("查看问题分组") }}
              </UiButton>
            </div>

            <div v-if="allGroups.length" class="st-rc-layout">
              <UiScrollArea ref="rcGroupsRef" as="nav" class="st-rc-groups" axis="y" :aria-label="t('规则配置分组')">
                <template v-if="displayedRcGroups.length">
                  <div
                    v-for="{ group, visIdx } in displayedRcGroups"
                    :key="group.name"
                    :ref="(el) => setRcGroupRef(group.name, el)"
                    role="button"
                    tabindex="0"
                    class="st-rc-group-btn"
                    :class="{
                      'is-active': activeGroup?.name === group.name,
                      'is-drag-ghost': rcGroupDrag.dragFrom.value === visIdx,
                    }"
                    :aria-current="activeGroup?.name === group.name ? 'true' : undefined"
                    :title="group.name"
                    @click="activeGroupName = group.name"
                    @keydown.enter.prevent="activeGroupName = group.name"
                    @keydown.space.prevent="activeGroupName = group.name"
                  >
                    <span
                      v-if="canDragRcGroups"
                      class="st-rc-drag-handle st-rc-drag-handle--group"
                      :title="t('拖拽调整顺序')"
                      :aria-label="t('拖拽调整顺序')"
                      @click.stop
                      @pointerdown="onRcGroupHandlePointerDown(visIdx, $event)"
                    >
                      <GripVertical class="h-3.5 w-3.5" />
                    </span>
                    <span class="st-rc-group-btn__name">{{ group.name }}</span>
                    <span class="st-rc-group-btn__meta">
                      <span
                        v-if="groupIssueCount(group.name) > 0"
                        class="st-rc-group-issue"
                        :class="{ 'is-error': groupIssueSeverity(group.name) === 'error' }"
                        :title="t('{count} 项规则配置需要处理', { count: groupIssueCount(group.name) })"
                        :aria-label="t('{count} 项规则配置需要处理', { count: groupIssueCount(group.name) })"
                      >
                        <TriangleAlert class="h-3 w-3" aria-hidden="true" />
                        <span>{{ groupIssueCount(group.name) }}</span>
                      </span>
                      <Star
                        v-if="isDefaultGroup(group.name)"
                        class="st-rc-default-star"
                        :aria-label="t('包含默认项')"
                      />
                      <span class="st-rc-count">
                        {{ group.matched < group.total ? `${group.matched}/${group.total}` : group.total }}
                      </span>
                    </span>
                  </div>
                </template>
                <p v-else class="st-rc-groups-empty">{{ t("没有匹配的分组") }}</p>
              </UiScrollArea>

              <section v-if="activeGroup" class="st-rc-panel" :aria-label="t('分组 {name}', { name: activeGroup.name })">
                <header class="st-rc-panel-head">
                  <div class="st-rc-panel-title">
                    <div class="st-rc-panel-title-row">
                      <h4>{{ activeGroup.name }}</h4>
                      <span
                        v-if="groupIssueCount(activeGroup.name) > 0"
                        class="st-rc-panel-issue"
                        :class="{ 'is-error': groupIssueSeverity(activeGroup.name) === 'error' }"
                      >
                        <TriangleAlert class="h-3 w-3" aria-hidden="true" />
                        {{ t("{count} 项需处理", { count: groupIssueCount(activeGroup.name) }) }}
                      </span>
                    </div>
                    <p>
                      {{
                        activeGroup.matched < activeGroup.total
                          ? t("匹配 {matched} / 共 {total} 项", {
                              matched: activeGroup.matched,
                              total: activeGroup.total,
                            })
                          : t("{count} 项规则配置", { count: activeGroup.total })
                      }}
                    </p>
                  </div>
                  <div class="st-rc-panel-actions">
                    <UiButton
                      type="button"
                      variant="quiet"
                      size="sm"
                      class="st-rc-compact-btn"
                      :title="t('重命名分组')"
                      :aria-label="t('重命名分组')"
                      @click="openRenameGroup(activeGroup.name)"
                    >
                      <Pencil class="h-3.5 w-3.5" />
                      <span class="st-rc-btn-text">{{ t("重命名") }}</span>
                    </UiButton>
                    <UiButton
                      type="button"
                      variant="danger-quiet"
                      size="sm"
                      class="st-rc-compact-btn"
                      :disabled="groupHasProtected(activeGroup.name)"
                      :title="groupHasProtected(activeGroup.name) ? t('分组内包含由规则管理托管的规则配置，无法删除该分组') : t('删除分组')"
                      :aria-label="t('删除分组')"
                      @click="requestDeleteGroup(activeGroup.name)"
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                      <span class="st-rc-btn-text">{{ t("删除分组") }}</span>
                    </UiButton>
                    <UiButton type="button" variant="primary" size="sm" @click="openConfigCreate">
                      <Plus class="h-3.5 w-3.5" />
                      {{ t("新增规则配置") }}
                    </UiButton>
                  </div>
                </header>

                <UiScrollArea v-if="activeGroup.entries.length" ref="rcItemsRef" :key="activeGroup.name" as="ul" class="st-rc-items" axis="y">
                  <li
                    v-for="{ entry, visIdx } in displayedRcItems"
                    :key="entry.index"
                    :ref="(el) => setRcItemRef(entry.index, el)"
                    class="st-rc-item"
                    :class="{
                      'has-issue': entryIssues(entry).length > 0,
                      'has-warning': entryIssueSeverity(entry) === 'warning',
                      'has-error': entryIssueSeverity(entry) === 'error',
                      'is-drag-ghost': rcItemDrag.dragFrom.value === visIdx,
                    }"
                    :data-issue-index="entry.index"
                  >
                    <div class="st-rc-item-head">
                      <span
                        v-if="canDragRcItems"
                        class="st-rc-drag-handle"
                        :title="t('拖拽调整顺序')"
                        :aria-label="t('拖拽调整顺序')"
                        @click.stop
                        @pointerdown="onRcItemHandlePointerDown(visIdx, $event)"
                      >
                        <GripVertical class="h-4 w-4" />
                      </span>
                      <div class="st-rc-item-main">
                      <div class="st-rc-item-title">
                        <span class="st-rc-item-name" :title="entry.item.label">{{ entry.item.label }}</span>
                        <el-tag
                          v-if="entry.item.builtinId || entry.item.dynamicRuleId"
                          class="st-pill st-pill--compact st-rc-default-tag"
                        >
                          {{ t("规则") }}
                        </el-tag>
                        <el-tag
                          v-if="entry.index === defaultIndex"
                          class="st-pill st-pill--compact st-rc-default-tag"
                        >
                          {{ t("默认") }}
                        </el-tag>
                        <span
                          v-for="(tag, tagIndex) in entry.item.tags ?? []"
                          :key="`${entry.index}-${tagIndex}`"
                          class="st-rc-tag"
                          :style="tagStyle(tag.color)"
                        >
                          {{ tag.text }}
                        </span>
                      </div>
                      <p
                        v-if="internalRuleId(entry.item.url)"
                        class="st-rc-item-url"
                        :title="t('内部规则引用，不对外暴露地址')"
                      >
                        {{ t("内部规则引用 · {id}", { id: internalRuleId(entry.item.url) }) }}
                      </p>
                      <p v-else class="st-rc-item-url mono" :title="entry.item.url">{{ entry.item.url }}</p>
                      <ul v-if="entryIssues(entry).length > 0" class="st-rc-item-issues">
                        <li
                          v-for="issue in entryIssues(entry)"
                          :key="issue.key"
                          class="st-rc-item-issue"
                          :class="issue.severity === 'error' ? 'is-error' : 'is-warning'"
                        >
                          <TriangleAlert class="h-3 w-3 shrink-0" aria-hidden="true" />
                          <span class="st-rc-item-issue-badge">{{ issue.badge }}</span>
                          <span class="st-rc-item-issue-text">{{ issue.message }}</span>
                        </li>
                      </ul>
                      </div>
                    </div>
                    <div class="st-rc-item-actions">
                      <UiButton
                        v-if="entry.index !== defaultIndex"
                        type="button"
                        variant="quiet"
                        size="sm"
                        :title="t('设为默认')"
                        :aria-label="t('设为默认')"
                        :disabled="Boolean(searchQuery)"
                        @click="setDefaultConfig(entry)"
                      >
                        <Star class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("设为默认") }}</span>
                      </UiButton>
                      <UiButton
                        v-if="entry.item.dynamicRuleId || entry.item.url.trim()"
                        type="button"
                        variant="quiet"
                        size="sm"
                        :loading="inspectingConfigKey === inspectConfigKey(entry)"
                        :disabled="Boolean(inspectingConfigKey) && inspectingConfigKey !== inspectConfigKey(entry)"
                        :title="t('检验规则')"
                        :aria-label="t('检验规则')"
                        @click="inspectRemoteConfig(entry)"
                      >
                        <ScanSearch class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("检验") }}</span>
                      </UiButton>
                      <UiButton
                        type="button"
                        variant="quiet"
                        size="sm"
                        :title="t('编辑规则配置')"
                        :aria-label="t('编辑规则配置')"
                        @click="openConfigEdit(entry)"
                      >
                        <Pencil class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("编辑") }}</span>
                      </UiButton>
                      <UiButton
                        v-if="!entry.item.builtinId && !entry.item.dynamicRuleId"
                        type="button"
                        variant="danger-quiet"
                        size="sm"
                        :title="t('删除规则配置')"
                        :aria-label="t('删除规则配置')"
                        @click="requestDeleteConfig(entry)"
                      >
                        <Trash2 class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("删除") }}</span>
                      </UiButton>
                    </div>
                  </li>
                </UiScrollArea>
                <div v-else class="st-rc-panel-empty">
                  <p>{{ searchQuery ? t("当前分组内没有匹配的规则配置") : t("该分组暂无规则配置") }}</p>
                  <UiButton v-if="!searchQuery" type="button" variant="quiet" size="sm" @click="openConfigCreate">
                    <Plus class="h-3.5 w-3.5" />
                    {{ t("新增规则配置") }}
                  </UiButton>
                </div>
              </section>

              <div v-else class="st-rc-empty">
                <span class="st-rc-empty-icon" aria-hidden="true"><Search class="h-5 w-5" /></span>
                <p class="st-rc-empty-title">{{ t("没有匹配的规则配置") }}</p>
                <p class="st-rc-empty-desc">{{ t("换一个关键词，或清空搜索查看全部分组。") }}</p>
                <UiButton type="button" variant="quiet" size="sm" @click="remoteConfigSearch = ''">
                  {{ t("清空搜索") }}
                </UiButton>
              </div>
            </div>

            <div v-else class="st-rc-empty st-rc-empty--global">
              <span class="st-rc-empty-icon" aria-hidden="true"><Globe class="h-5 w-5" /></span>
              <p class="st-rc-empty-title">{{ t("暂无规则配置分组") }}</p>
              <p class="st-rc-empty-desc">
                {{ t("新建分组并添加规则配置后，它们就会显示在公开页的规则配置下拉列表中。") }}
              </p>
              <UiButton type="button" variant="primary" size="sm" @click="openGroupCreate">
                <FolderPlus class="h-3.5 w-3.5" />
                {{ t("新增分组") }}
              </UiButton>
            </div>
          </div>
        </section>

        <section
          id="public-more-settings"
          class="st-card st-settings-section st-public-section st-more-settings lg:col-span-2"
        >
          <header class="st-settings-section-head st-public-section-head st-more-settings-head">
            <div class="st-settings-head-main st-more-settings-title">
              <span class="st-head-icon st-head-icon--blue">
                <SlidersHorizontal class="h-3.5 w-3.5" />
              </span>
              <div class="st-public-section-heading">
                <div class="st-public-section-title-row">
                  <h3>{{ t("更多设置") }}</h3>
                  <el-tag
                    class="st-pill st-pill--compact st-more-settings-status"
                    :class="publicServiceStatusClass"
                  >
                    {{
                      t("公开服务 {enabled}/{total} 已开启", {
                        enabled: publicServiceEnabledCount,
                        total: PUBLIC_SERVICE_SWITCHES.length,
                      })
                    }}
                  </el-tag>
                </div>
                <p>{{ t("公开服务、短链与页脚版本标识") }}</p>
              </div>
            </div>
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              class="st-more-settings-toggle"
              :aria-expanded="moreSettingsOpen"
              aria-controls="public-more-settings-body"
              @click="moreSettingsOpen = !moreSettingsOpen"
            >
              {{ moreSettingsOpen ? t("收起设置") : t("展开设置") }}
              <ChevronDown
                class="h-3.5 w-3.5 transition-transform duration-300 ease-out"
                :class="{ 'rotate-180': moreSettingsOpen }"
                aria-hidden="true"
              />
            </UiButton>
          </header>
          <div
            id="public-more-settings-body"
            class="st-reveal"
            :class="{ 'is-open': moreSettingsOpen }"
            :inert="!moreSettingsOpen"
            :aria-hidden="!moreSettingsOpen"
          >
            <div class="st-reveal__inner">
              <div class="st-reveal__content st-more-settings-body">
                <section id="public-services" class="st-more-block">
                  <header class="st-more-block-head">
                    <span class="st-head-icon st-head-icon--blue">
                      <Power class="h-3.5 w-3.5" />
                    </span>
                    <div class="min-w-0">
                      <h4>{{ t("公开服务") }}</h4>
                      <p class="st-more-block-desc">
                        {{ t("控制公网监听端口上的公开入口；关闭后对应入口（包括已有短链与聚合订阅链接）统一返回 404 页面，数据与配置仍会保留，不影响后台管理。") }}
                        {{ t("健康检查、/version 与脱敏回调不受这些开关影响。") }}
                      </p>
                    </div>
                  </header>
                  <p class="st-service-relation-note">
                    {{ t("依赖关系：短链服务需要订阅转换接口可用，公开短链创建接口还依赖公开页；已生成短链的 /d/* 访问只依赖短链服务与订阅转换接口。订阅转换接口与聚合订阅相互独立。") }}
                  </p>
                  <div
                    id="public-base-url-field"
                    class="st-public-base-field"
                    :class="{ 'is-spotlight': baseUrlSpotlight }"
                  >
                    <label class="st-label">{{ t("公开访问地址") }}</label>
                    <el-input
                      v-model="form.publicBaseUrl"
                      :aria-label="t('公开访问地址')"
                      class="mono"
                      placeholder="https://sub.example.com"
                      :class="{ 'st-field-invalid': Boolean(fieldErrors.publicBaseUrl) }"
                      :aria-invalid="Boolean(fieldErrors.publicBaseUrl)"
                    />
                    <p v-if="fieldErrors.publicBaseUrl" class="st-field-error" role="alert">
                      {{ fieldErrors.publicBaseUrl }}
                    </p>
                    <p v-else class="st-hint">
                      {{ t("仅用于拼接对外展示、复制、二维码与一键导入链接（如 https://sub.example.com，不要带路径）；规则转换与后端数据交互直接绑定当前服务，不依赖此项。") }}
                    </p>
                  </div>
                  <div class="st-more-switches">
                    <article class="st-service-card st-service-card--page" :class="{ 'is-off': !form.publicPageEnabled }">
                      <div class="st-service-card-main">
                        <span class="st-service-card-icon" aria-hidden="true">
                          <Globe class="h-4 w-4" />
                        </span>
                        <div class="min-w-0">
                          <h5 class="st-service-card-title">{{ t("公开页") }}</h5>
                          <p class="st-service-card-desc">
                            {{ t("控制公开页、/ui/* 资源、公开页配置接口与公开短链创建接口；关闭后这些入口统一返回 404，订阅转换接口与其他公开服务不受影响。") }}
                          </p>
                        </div>
                      </div>
                      <div class="st-service-card-foot">
                        <div class="st-service-chips" aria-hidden="true">
                          <code class="st-service-chip">/</code>
                          <code class="st-service-chip">/ui/*</code>
                          <code class="st-service-chip">/api/public/*</code>
                        </div>
                        <UiStateSwitch
                          v-model="form.publicPageEnabled"
                          :label="t('启用公开页')"
                          :on-text="t('已开启')"
                          :off-text="t('已关闭')"
                        />
                      </div>
                    </article>
                    <article class="st-service-card st-service-card--convert" :class="{ 'is-off': !form.publicConvertEnabled }">
                      <div class="st-service-card-main">
                        <span class="st-service-card-icon" aria-hidden="true">
                          <ArrowLeftRight class="h-4 w-4" />
                        </span>
                        <div class="min-w-0">
                          <h5 class="st-service-card-title">{{ t("订阅转换接口") }}</h5>
                          <p class="st-service-card-desc">
                            {{ t("控制 /sub、/convert 等公开转换接口；关闭后这些接口统一返回 404，并导致短链 /d/* 与公开创建接口一并不可用。") }}
                          </p>
                        </div>
                      </div>
                      <div class="st-service-card-foot">
                        <div class="st-service-chips" aria-hidden="true">
                          <code class="st-service-chip">/sub</code>
                          <code class="st-service-chip">/convert</code>
                        </div>
                        <UiStateSwitch
                          v-model="form.publicConvertEnabled"
                          :label="t('启用订阅转换接口')"
                          :on-text="t('已开启')"
                          :off-text="t('已关闭')"
                        />
                      </div>
                    </article>
                    <article class="st-service-card st-service-card--short" :class="{ 'is-off': !form.shortLinkEnabled, 'has-warning': form.shortLinkEnabled && !form.publicConvertEnabled }">
                      <div class="st-service-card-main">
                        <span class="st-service-card-icon" aria-hidden="true">
                          <Link2 class="h-4 w-4" />
                        </span>
                        <div class="min-w-0">
                          <h5 class="st-service-card-title">{{ t("短链服务") }}</h5>
                          <p class="st-service-card-desc">
                            {{ t("控制 /d/* 短链访问与公开短链创建接口；关闭后两者均返回 404，已生成的短链记录仍会保留但暂不可访问。") }}
                          </p>
                          <p v-if="form.shortLinkEnabled && !form.publicConvertEnabled" class="st-service-card-warn" role="status">
                            {{ t("订阅转换接口已关闭：短链 /d/* 与公开创建接口均返回 404") }}
                          </p>
                          <p
                            v-else-if="form.shortLinkEnabled && form.publicConvertEnabled && !form.publicPageEnabled"
                            class="st-service-card-note"
                            role="status"
                          >
                            {{ t("公开页已关闭：公开创建接口返回 404，已有短链仍可访问") }}
                          </p>
                        </div>
                      </div>
                      <div class="st-service-card-foot">
                        <div class="st-service-chips" aria-hidden="true">
                          <code class="st-service-chip">/d/*</code>
                        </div>
                        <UiStateSwitch
                          v-model="form.shortLinkEnabled"
                          :label="t('启用短链服务')"
                          :on-text="t('已开启')"
                          :off-text="t('已关闭')"
                        />
                      </div>
                    </article>
                    <article class="st-service-card st-service-card--agg" :class="{ 'is-off': !form.publicAggregationEnabled }">
                      <div class="st-service-card-main">
                        <span class="st-service-card-icon" aria-hidden="true">
                          <Layers class="h-4 w-4" />
                        </span>
                        <div class="min-w-0">
                          <h5 class="st-service-card-title">{{ t("聚合订阅") }}</h5>
                          <p class="st-service-card-desc">
                            {{ t("控制 /agg/* 私有聚合订阅链接；关闭后所有聚合订阅入口（包括已启用的分组）均返回 404，订阅源与分组配置仍会保留。") }}
                          </p>
                        </div>
                      </div>
                      <div class="st-service-card-foot">
                        <div class="st-service-chips" aria-hidden="true">
                          <code class="st-service-chip">/agg/*</code>
                        </div>
                        <UiStateSwitch
                          v-model="form.publicAggregationEnabled"
                          :label="t('启用聚合订阅')"
                          :on-text="t('已开启')"
                          :off-text="t('已关闭')"
                        />
                      </div>
                    </article>
                  </div>
                </section>

                <section id="public-shortlink" class="st-more-block">
                  <header class="st-more-block-head">
                    <span class="st-head-icon st-head-icon--blue">
                      <Link2 class="h-3.5 w-3.5" />
                    </span>
                    <div class="min-w-0">
                      <h4>{{ t("短链") }}</h4>
                      <p class="st-more-block-desc">
                        {{ t("短链服务总开关位于「更多设置 → 公开服务」中；关闭后公开创建接口与短链访问均返回 404。短链依赖订阅转换接口，公开创建入口还依赖公开页。") }}
                      </p>
                    </div>
                  </header>
                  <div class="st-more-block-body">
                    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                      <div>
                        <label class="st-label st-label--required">{{ t("默认有效期（天）") }}</label>
                        <el-input-number
                          v-model="form.shortLinkDefaultTtlDays"
                          :aria-label="t('短链默认有效期（天）')"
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
                          {{ t("默认 90 天（约 3 个月），只对新建短链生效，单条短链可单独设置") }}
                        </p>
                      </div>
                      <div>
                        <label class="st-label st-label--required">{{ t("公开创建频率上限（次/分钟/IP）") }}</label>
                        <el-input-number
                          v-model="form.shortLinkCreatePerMinute"
                          :aria-label="t('公开创建短链频率上限（次/分钟/IP）')"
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
                          {{ t("每个 IP 每分钟在公开页生成短链的次数上限；访问短链仍受访问限流保护") }}
                        </p>
                      </div>
                    </div>
                    <div class="st-inline-switch-row">
                      <div class="min-w-0">
                        <h5 class="st-settings-block-title">{{ t("访问自动续期") }}</h5>
                        <p class="st-settings-block-desc">
                          {{ t("每次有效访问都会把过期时间顺延为当前时间加上短链有效天数，例如只剩 1 天时访问会重新变成 90 天") }}
                        </p>
                      </div>
                      <UiStateSwitch
                        v-model="form.shortLinkSlidingRenewal"
                        :label="t('访问自动续期')"
                        :on-text="t('已开启')"
                        :off-text="t('已关闭')"
                      />
                    </div>
                    <p class="st-hint">
                      {{ t("访问 /d/&lt;code&gt; 会直接走本站 /sub 的转换、防护、缓存和日志流程，日志里会同时记录短码与完整链接。") }}
                    </p>
                  </div>
                </section>

                <section id="public-version" class="st-more-block">
                  <header class="st-more-block-head">
                    <span class="st-head-icon st-head-icon--cyan">
                      <Tag class="h-3.5 w-3.5" />
                    </span>
                    <div class="min-w-0">
                      <h4>{{ t("页脚与版本标识") }}</h4>
                    </div>
                  </header>
                  <div class="st-more-block-body">
                    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                      <div>
                        <label class="st-label">{{ t("提供者名称") }}</label>
                        <el-input
                          v-model="form.versionProvider"
                          :aria-label="t('提供者名称')"
                          maxlength="64"
                          :placeholder="t('例如 mus')"
                          class="mono"
                        />
                        <p class="st-hint">{{ t("留空则不显示提供者；保存后会同步更新公开页页脚和 /version 返回结果。") }}</p>
                      </div>
                      <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                        <p class="text-[11px] tracking-[0.06em] text-ink-3">{{ t("当前 /version 返回") }}</p>
                        <code class="mono mt-1 block break-all text-[12px] text-ink">{{ versionPreview }}</code>
                      </div>
                    </div>
                  </div>
                </section>
              </div>
            </div>
          </div>
        </section>
      </form>
    </template>

    <UiDialog
      :open="configDialogOpen"
      size="md"
      :title="configDialogTitle"
      :description="configDialogDescription"
      @update:open="(value) => !value && (configDialogOpen = false)"
    >
      <form id="remote-config-editor" class="st-rc-editor space-y-3" @submit.prevent="submitConfigEditor">
        <div>
          <label class="st-label st-label--required" for="remote-config-group">
            {{ configDialogMode === "group" ? t("分组名称") : t("分组") }}
          </label>
          <el-input
            v-if="configDialogMode === 'group'"
            id="remote-config-group"
            v-model="configForm.group"
            maxlength="40"
            :placeholder="t('例如 我的规则')"
            autocomplete="off"
          />
          <el-select
            v-else
            id="remote-config-group"
            v-model="configForm.group"
            class="st-el-select w-full"
            filterable
            allow-create
            default-first-option
            :show-arrow="false"
            :offset="POPUP_OFFSET"
            :aria-label="t('分组')"
            :placeholder="t('选择或输入新分组名称')"
          >
            <el-option v-for="name in groupNameOptions" :key="name" :label="name" :value="name" />
          </el-select>
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-label">{{ t("名称") }}</label>
          <el-input
            id="remote-config-label"
            v-model="configForm.label"
            maxlength="200"
            :placeholder="t('例如 CM_Online 默认版')"
            autocomplete="off"
          />
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-url">{{ t("规则地址") }}</label>
          <div
            v-if="configForm.builtinId || configForm.dynamicRuleId || internalRuleId(configForm.url)"
            class="flex items-center rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-2"
            :title="t('内部规则引用，不对外暴露地址')"
          >
            {{
              t("内部规则引用 · {id}", {
                id: internalRuleId(configForm.url) || configForm.dynamicRuleId || configForm.builtinId,
              })
            }}
          </div>
          <el-input
            v-else
            id="remote-config-url"
            v-model="configForm.url"
            maxlength="1024"
            placeholder="https://example.com/config.ini"
            autocomplete="off"
            spellcheck="false"
          />
          <p v-if="configForm.builtinId || configForm.dynamicRuleId" class="st-hint mt-1">
            {{ t("规则地址由系统生成，可调整分组、名称、标签、顺序与默认标记。") }}
          </p>
        </div>
        <div class="st-rc-tag-editor">
          <div class="st-rc-tag-editor-head">
            <span class="st-label">{{ t("标签（可选）") }}</span>
            <span class="st-hint">
              {{ t("如「推荐」，最多 {count} 个；文字与颜色会同步显示在公开页选项和选中项中。", { count: REMOTE_CONFIG_MAX_TAGS }) }}
            </span>
          </div>
          <div v-if="configForm.tags.length" class="st-rc-tag-rows">
            <div v-for="(tag, index) in configForm.tags" :key="index" class="st-rc-tag-row">
              <TagColorPicker
                :model-value="tag.color"
                :palette="presetTagColors"
                :preview-text="tag.text"
                :label="t('标签 {index} 颜色', { index: index + 1 })"
                @update:model-value="(color) => (tag.color = color)"
                @edit-palette="openPaletteDialog"
              />
              <el-input
                v-model="tag.text"
                :maxlength="REMOTE_CONFIG_TAG_TEXT_MAX"
                :placeholder="t('标签文字，如 推荐')"
                :aria-label="t('标签 {index} 文字', { index: index + 1 })"
                clearable
              />
              <button
                type="button"
                class="st-rc-tag-remove"
                :aria-label="t('移除标签 {index}', { index: index + 1 })"
                :title="t('移除标签')"
                @click="removeConfigTag(index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("移除") }}</span>
              </button>
            </div>
          </div>
          <UiButton
            type="button"
            variant="quiet"
            class="st-rc-tag-add"
            :disabled="configForm.tags.length >= REMOTE_CONFIG_MAX_TAGS"
            @click="addConfigTag"
          >
            <Plus class="h-3.5 w-3.5" />
            {{ t("添加标签") }}
          </UiButton>
        </div>
        <p v-if="configFormError" class="st-field-error" role="alert">{{ configFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="configDialogOpen = false">{{ t("取消") }}</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitConfigEditor">
          {{
            configDialogMode === "edit"
              ? t("保存修改")
              : configDialogMode === "group"
                ? t("创建分组")
                : t("添加规则配置")
          }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="paletteDialogOpen"
      size="sm"
      :title="t('编辑预设色板')"
      :description="t('这些颜色会显示在标签颜色弹层中，点击色块即可快速选用；修改在保存公开服务配置后生效。')"
      @update:open="(value) => !value && closePaletteDialog()"
    >
      <div class="st-tag-palette-editor">
        <div class="st-tag-palette-grid">
          <div v-for="(color, index) in form.remoteConfigTagPalette" :key="index" class="st-tag-palette-chip">
            <label
              class="st-tag-palette-swatch"
              :style="{ '--swatch-color': normalizeHexColor(color) ?? '#2563eb' }"
              :title="t('点击修改颜色')"
            >
              <input
                type="color"
                class="st-tag-palette-color"
                :value="normalizeHexColor(color) ?? '#2563eb'"
                :aria-label="t('预设颜色 {index}', { index: index + 1 })"
                @input="handlePaletteColorInput(index, $event)"
              />
              <span class="st-tag-palette-dot" aria-hidden="true"></span>
            </label>
            <button
              type="button"
              class="st-tag-palette-remove"
              :disabled="form.remoteConfigTagPalette.length <= 1"
              :aria-label="t('移除预设颜色 {index}', { index: index + 1 })"
              :title="form.remoteConfigTagPalette.length <= 1 ? t('至少保留一个预设颜色') : t('移除颜色')"
              @click="removePaletteColor(index)"
            >
              <X class="h-3 w-3" />
            </button>
          </div>
          <button
            v-if="form.remoteConfigTagPalette.length < REMOTE_CONFIG_TAG_PALETTE_MAX"
            type="button"
            class="st-tag-palette-add"
            :aria-label="t('添加预设颜色')"
            :title="t('添加颜色')"
            @click="addPaletteColor"
          >
            <Plus class="h-4 w-4" />
          </button>
        </div>
        <p class="st-tag-palette-meta">
          {{ t("{current} / {max} 个颜色 · 点击色块修改，右上角可移除", { current: form.remoteConfigTagPalette.length, max: REMOTE_CONFIG_TAG_PALETTE_MAX }) }}
        </p>
        <p v-if="paletteError" class="st-field-error" role="alert">{{ paletteError }}</p>
        <p v-if="fieldErrors.remoteConfigTagPalette" class="st-field-error" role="alert">
          {{ fieldErrors.remoteConfigTagPalette }}
        </p>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="resetPalette">
          <RotateCcw class="h-3.5 w-3.5" />
          {{ t("恢复默认") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="closePaletteDialog">{{ t("完成") }}</UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="renameDialogOpen"
      size="sm"
      :title="t('重命名分组')"
      :description="t('重命名后，该分组下的所有规则配置会一起更新，保存后生效。')"
      @update:open="(value) => !value && (renameDialogOpen = false)"
    >
      <form id="remote-group-rename-form" class="space-y-3" @submit.prevent="submitRenameGroup">
        <div>
          <label class="st-label st-label--required" for="remote-group-rename">{{ t("分组名称") }}</label>
          <el-input
            id="remote-group-rename"
            v-model="renameForm.name"
            maxlength="40"
            :placeholder="t('输入新的分组名称')"
            autocomplete="off"
          />
        </div>
        <p v-if="renameFormError" class="st-field-error" role="alert">{{ renameFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="renameDialogOpen = false">{{ t("取消") }}</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitRenameGroup">{{ t("保存名称") }}</UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="exportDialogOpen"
      size="xl"
      :title="t('批量导出规则配置')"
      :description="t('勾选要导出的分组或规则配置项，导出为 JSON 备份，可在其他环境或本页批量导入。')"
      @update:open="(value) => !value && (exportDialogOpen = false)"
    >
      <template #icon>
        <span class="st-transfer-dialog-icon st-transfer-dialog-icon--export"><Download class="h-4 w-4" /></span>
      </template>
      <div class="st-transfer-shell st-transfer-shell--export st-export-shell">
        <section class="st-export-hero" aria-labelledby="export-hero-title">
          <div class="st-export-hero-main">
            <span class="st-export-hero-icon" aria-hidden="true"><PackageOpen class="h-5 w-5" /></span>
            <div class="st-export-hero-copy">
              <div class="st-export-hero-head">
                <p id="export-hero-title" class="st-export-hero-eyebrow">{{ t("当前导出选择") }}</p>
                <span class="st-export-state" :class="'is-' + exportSelectionState" aria-live="polite">
                  {{ exportSelectionStateLabel }}
                </span>
              </div>
              <div class="st-export-metrics">
                <div class="st-export-metric">
                  <span class="st-export-metric-label">{{ t("待导出分组") }}</span>
                  <span class="st-export-metric-value">{{ exportSelectedGroupCount }}<small> / {{ exportTree.length }}</small></span>
                </div>
                <span class="st-export-metric-sep" aria-hidden="true"></span>
                <div class="st-export-metric">
                  <span class="st-export-metric-label">{{ t("规则配置项") }}</span>
                  <span class="st-export-metric-value">{{ exportSelected.length }}<small> / {{ form.remoteConfigs.length }}</small></span>
                </div>
              </div>
              <p class="st-export-hero-note">
                <Info class="h-3 w-3" aria-hidden="true" />
                {{ t("包含尚未保存的修改") }}
              </p>
            </div>
            <div class="st-export-select-group" role="group" :aria-label="t('批量选择')">
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="st-export-select-btn"
                :disabled="exportSelected.length === form.remoteConfigs.length"
                @click="selectAllExport"
              >
                <CheckCheck class="h-3.5 w-3.5" aria-hidden="true" />
                {{ t("全选") }}
              </UiButton>
              <span class="st-export-select-divider" aria-hidden="true"></span>
              <UiButton
                type="button"
                variant="ghost"
                size="sm"
                class="st-export-select-btn"
                :disabled="exportSelected.length === 0"
                @click="clearExportSelection"
              >
                <X class="h-3.5 w-3.5" aria-hidden="true" />
                {{ t("清空选择") }}
              </UiButton>
            </div>
          </div>
          <div
            class="st-export-progress"
            role="progressbar"
            :aria-label="t('选择进度')"
            aria-valuemin="0"
            aria-valuemax="100"
            :aria-valuenow="exportSelectionPercent"
          >
            <span class="st-export-progress-fill" :style="{ width: exportSelectionPercent + '%' }"></span>
          </div>
        </section>
        <div v-if="exportTree.length === 0" class="st-export-empty">
          <span class="st-export-empty-icon" aria-hidden="true"><PackageOpen class="h-5 w-5" /></span>
          <p class="st-transfer-empty">{{ t("暂无可导出的规则配置") }}</p>
        </div>
        <template v-else>
          <div class="st-transfer-listbar st-export-toolbar">
            <div class="st-transfer-listbar-title st-export-toolbar-title">
              <span>{{ t("选择导出内容") }}</span>
              <span class="st-transfer-listbar-meta">{{ t("{groups} 个分组 · {items} 项规则配置", { groups: exportTree.length, items: form.remoteConfigs.length }) }}</span>
            </div>
            <div class="st-transfer-listbar-actions st-export-toolbar-actions">
              <UiButton type="button" variant="ghost" size="sm" @click="expandAllExport">
                <ChevronsUpDown class="h-3.5 w-3.5" aria-hidden="true" />
                {{ t("展开全部") }}
              </UiButton>
              <UiButton type="button" variant="ghost" size="sm" @click="collapseAllExport">
                <ChevronsDownUp class="h-3.5 w-3.5" aria-hidden="true" />
                {{ t("收起全部") }}
              </UiButton>
            </div>
          </div>
          <div class="st-transfer-scroll st-export-scroll">
            <article
              v-for="(group, groupIndex) in exportTree"
              :key="group.name"
              class="st-transfer-card st-export-group"
              :class="{
                'is-selected': exportGroupSelectedCount(group) > 0,
                'is-expanded': exportExpanded.includes(group.name),
              }"
            >
              <header class="st-transfer-card-head st-export-group-head">
                <el-checkbox
                  :model-value="isExportGroupAll(group)"
                  :indeterminate="isExportGroupPartial(group)"
                  :aria-label="t('选择分组 {name}', { name: group.name })"
                  @change="(value: unknown) => toggleExportGroup(group, Boolean(value))"
                />
                <button
                  type="button"
                  class="st-transfer-card-toggle st-export-group-toggle"
                  :aria-expanded="exportExpanded.includes(group.name)"
                  @click="toggleExportExpanded(group.name)"
                >
                  <span class="st-export-group-avatar" :class="exportGroupTone(groupIndex)" aria-hidden="true">
                    {{ exportGroupInitial(group.name) }}
                  </span>
                  <span class="st-export-group-copy">
                    <span class="st-transfer-card-name">{{ group.name }}</span>
                    <span class="st-export-group-sub">{{ exportGroupStatusText(group) }}</span>
                  </span>
                  <span
                    class="st-transfer-card-count st-export-group-count"
                    :class="{ 'is-selected': isExportGroupAll(group), 'is-partial': isExportGroupPartial(group) }"
                  >
                    {{ t("{selected} / {total} 项", { selected: exportGroupSelectedCount(group), total: group.entries.length }) }}
                  </span>
                  <span class="st-export-expand" :class="{ 'is-open': exportExpanded.includes(group.name) }" aria-hidden="true">
                    <ChevronDown class="h-4 w-4" />
                  </span>
                </button>
              </header>
              <UiCollapse :open="exportExpanded.includes(group.name)">
                <ul class="st-export-items">
                  <li v-for="entry in group.entries" :key="entry.index" class="st-export-item-row">
                    <button
                      type="button"
                      class="st-export-item"
                      :class="exportSelectedSet.has(entry.index) ? 'is-selected' : 'is-unselected'"
                      role="checkbox"
                      :aria-checked="exportSelectedSet.has(entry.index)"
                      :aria-label="t('选择 {label}', { label: entry.item.label })"
                      @click="toggleExportItem(entry.index, !exportSelectedSet.has(entry.index))"
                    >
                      <span class="st-export-item-main">
                        <span class="st-export-item-title">
                          <span class="st-export-item-label">{{ entry.item.label }}</span>
                          <el-tag v-if="entry.item.isDefault || entry.index === defaultIndex" class="st-pill st-pill--compact">{{ t("默认") }}</el-tag>
                          <span v-for="(tag, tagIndex) in entry.item.tags ?? []" :key="tagIndex" class="st-rc-tag" :style="tagStyle(tag.color)">{{ tag.text }}</span>
                        </span>
                        <span
                          v-if="internalRuleId(entry.item.url)"
                          class="st-export-item-url"
                          :title="t('内部规则引用，不对外暴露地址')"
                        >
                          {{ t("内部规则引用 · {id}", { id: internalRuleId(entry.item.url) }) }}
                        </span>
                        <span v-else class="st-export-item-url mono" :title="entry.item.url">{{ entry.item.url }}</span>
                      </span>
                    </button>
                  </li>
                </ul>
              </UiCollapse>
            </article>
          </div>
        </template>
      </div>
      <template #footer>
        <span class="st-transfer-foot-summary st-export-foot-summary">
          <span class="st-export-foot-icon" aria-hidden="true"><Download class="h-3.5 w-3.5" /></span>
          <span>{{ t("将导出 {groups} 组 {items} 项规则配置", { groups: exportSelectedGroupCount, items: exportSelected.length }) }}</span>
        </span>
        <UiButton type="button" variant="quiet" size="sm" @click="exportDialogOpen = false">{{ t("取消") }}</UiButton>
        <UiButton type="button" variant="primary" size="sm" :disabled="exportSelected.length === 0" @click="exportSelectedConfigs">
          <Download class="h-3.5 w-3.5" />
          {{ t("导出选中项（{count}）", { count: exportSelected.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="dynamicRulePickerOpen"
      size="lg"
      :title="t('从规则库添加')"
      :description="t('选择已发布的规则并指定规则配置分组；规则地址由规则管理生成，保存公开服务配置后生效。')"
      @update:open="(value) => !value && closeDynamicRulePicker()"
    >
      <template #icon>
        <span class="st-transfer-dialog-icon st-transfer-dialog-icon--import"><Sparkles class="h-4 w-4" /></span>
      </template>
      <div class="space-y-3">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required" for="dynamic-rule-target-group">
              {{ t("加入分组") }}
            </label>
            <el-select
              id="dynamic-rule-target-group"
              v-model="dynamicRulePickerGroup"
              class="st-el-select w-full"
              filterable
              allow-create
              default-first-option
              :show-arrow="false"
              :offset="POPUP_OFFSET"
              :aria-label="t('加入分组')"
              :placeholder="t('选择或输入新分组名称')"
            >
              <el-option
                v-for="name in dynamicRuleGroupChoices"
                :key="name"
                :label="name === dynamicRuleDefaultGroup ? t('{name}（默认）', { name }) : name"
                :value="name"
              />
            </el-select>
            <p v-if="dynamicRuleDefaultGroup" class="st-hint mt-1">
              {{ t("默认分组为「{group}」，也可选择已有分组或输入新名称。", { group: dynamicRuleDefaultGroup }) }}
            </p>
          </div>
          <div>
            <label class="st-label" for="dynamic-rule-search">{{ t("搜索规则") }}</label>
            <el-input
              id="dynamic-rule-search"
              v-model="dynamicRulePickerQuery"
              :placeholder="t('按名称、说明或地址搜索')"
              clearable
              :prefix-icon="Search"
              @keydown.enter.prevent
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="st-hint">
            {{ t("已选择 {selected} 条，可添加 {available} 条", { selected: dynamicRulePickerSelected.length, available: pickableDynamicRules.length }) }}
          </span>
          <UiButton
            v-if="pickableDynamicRules.length"
            type="button"
            variant="quiet"
            size="sm"
            @click="toggleAllDynamicRules"
          >
            <CheckCheck class="h-3.5 w-3.5" />
            {{ allPickableDynamicSelected ? t("取消全选") : t("全选可添加") }}
          </UiButton>
        </div>

        <p v-if="dynamicRulePickerError" class="st-field-error" role="alert">
          {{ dynamicRulePickerError }}
        </p>

        <div v-if="dynamicRulePickerLoading" class="st-hint py-6 text-center">
          {{ t("正在加载规则…") }}
        </div>
        <div v-else-if="!publishedDynamicRules.length" class="st-rc-panel-empty py-6">
          <p>{{ t("暂无已发布的规则") }}</p>
          <p class="st-hint">{{ t("请先在「规则管理」中创建并发布规则。") }}</p>
        </div>
        <div v-else-if="!filteredDynamicRules.length" class="st-rc-panel-empty py-6">
          <p>{{ t("没有匹配的规则") }}</p>
          <UiButton type="button" variant="quiet" size="sm" @click="dynamicRulePickerQuery = ''">
            {{ t("清空搜索") }}
          </UiButton>
        </div>
        <ul v-else class="st-dyn-picker-list">
          <li
            v-for="rule in filteredDynamicRules"
            :key="rule.id"
            class="st-dyn-picker-item"
            :class="{
              'is-selected': dynamicRulePickerSelected.includes(rule.id),
              'is-existing': existingDynamicRuleIds.has(rule.id),
            }"
          >
            <button
              type="button"
              class="st-dyn-picker-row"
              :disabled="existingDynamicRuleIds.has(rule.id)"
              :aria-pressed="dynamicRulePickerSelected.includes(rule.id)"
              @click="toggleDynamicRuleSelection(rule.id)"
            >
              <span class="st-dyn-picker-check" aria-hidden="true">
                <Check v-if="existingDynamicRuleIds.has(rule.id) || dynamicRulePickerSelected.includes(rule.id)" class="h-3.5 w-3.5" />
              </span>
              <span class="st-dyn-picker-copy">
                <span class="st-dyn-picker-title">
                  <strong>{{ rule.name }}</strong>
                  <el-tag v-if="existingDynamicRuleIds.has(rule.id)" class="st-pill st-pill--compact">
                    {{ t("已添加") }}
                  </el-tag>
                </span>
                <span v-if="rule.description" class="st-dyn-picker-desc">{{ rule.description }}</span>
              </span>
            </button>
          </li>
        </ul>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="closeDynamicRulePicker">
          {{ t("取消") }}
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :disabled="dynamicRulePickerLoading || !dynamicRulePickerSelected.length"
          @click="submitDynamicRulePick"
        >
          {{ t("添加所选（{count}）", { count: dynamicRulePickerSelected.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="importDialogOpen"
      size="xl"
      :title="t('批量导入规则配置')"
      :description="importDialogDescription"
      @update:open="(value) => !value && closeImportDialog()"
    >
      <template #icon>
        <span class="st-transfer-dialog-icon st-transfer-dialog-icon--import"><Upload class="h-4 w-4" /></span>
      </template>
      <div class="st-transfer-shell">
        <div class="st-transfer-steps" role="list" :aria-label="t('导入步骤')">
          <div
            class="st-transfer-step"
            :class="{ 'is-active': importStep === 'pick', 'is-done': importStep === 'preview' }"
            role="listitem"
            :aria-current="importStep === 'pick' ? 'step' : undefined"
          >
            <span class="st-transfer-step-index">
              <Check v-if="importStep === 'preview'" class="h-3 w-3" aria-hidden="true" />
              <template v-else>1</template>
            </span>
            <span>{{ t("选择来源") }}</span>
          </div>
          <span class="st-transfer-step-line" aria-hidden="true"></span>
          <div
            class="st-transfer-step"
            :class="{ 'is-active': importStep === 'preview' }"
            role="listitem"
            :aria-current="importStep === 'preview' ? 'step' : undefined"
          >
            <span class="st-transfer-step-index">2</span>
            <span>{{ t("预览并确认") }}</span>
          </div>
        </div>

        <div v-if="importStep === 'pick'" class="st-import-pick">
          <div class="st-import-source-tabs" role="tablist" :aria-label="t('导入方式')">
            <button
              id="import-tab-file"
              type="button"
              role="tab"
              class="st-import-source-tab"
              :class="{ 'is-active': importSourceMode === 'file' }"
              :aria-selected="importSourceMode === 'file'"
              aria-controls="import-panel-file"
              @click="setImportSourceMode('file')"
            >
              <span class="st-import-source-tab-icon" aria-hidden="true"><Upload class="h-4 w-4" /></span>
              <span class="st-import-source-tab-copy">
                <strong>{{ t("上传 JSON 文件") }}</strong>
                <small>{{ t("拖入或选择文件") }}</small>
              </span>
            </button>
            <button
              id="import-tab-paste"
              type="button"
              role="tab"
              class="st-import-source-tab"
              :class="{ 'is-active': importSourceMode === 'paste' }"
              :aria-selected="importSourceMode === 'paste'"
              aria-controls="import-panel-paste"
              @click="setImportSourceMode('paste')"
            >
              <span class="st-import-source-tab-icon" aria-hidden="true"><ClipboardPaste class="h-4 w-4" /></span>
              <span class="st-import-source-tab-copy">
                <strong>{{ t("粘贴 JSON 内容") }}</strong>
                <small>{{ t("直接粘贴备份文本") }}</small>
              </span>
            </button>
            <button
              id="import-tab-url"
              type="button"
              role="tab"
              class="st-import-source-tab"
              :class="{ 'is-active': importSourceMode === 'url' }"
              :aria-selected="importSourceMode === 'url'"
              aria-controls="import-panel-url"
              @click="setImportSourceMode('url')"
            >
              <span class="st-import-source-tab-icon" aria-hidden="true"><Link2 class="h-4 w-4" /></span>
              <span class="st-import-source-tab-copy">
                <strong>{{ t("从地址导入") }}</strong>
                <small>{{ t("读取远程 JSON") }}</small>
              </span>
            </button>
          </div>

          <TabPanelTransition>
          <div
            v-if="importSourceMode === 'file'"
            key="file"
            id="import-panel-file"
            role="tabpanel"
            aria-labelledby="import-tab-file"
            class="st-import-pick-panel"
          >
            <div
              class="st-transfer-drop"
              :class="{ 'is-dragging': importDragging }"
              role="button"
              tabindex="0"
              :aria-label="t('选择 JSON 文件')"
              @click="triggerImportFile"
              @keydown.enter.prevent="triggerImportFile"
              @keydown.space.prevent="triggerImportFile"
              @dragover.prevent="onImportDragOver"
              @dragleave.prevent="importDragging = false"
              @drop.prevent="onImportDrop"
            >
              <span class="st-transfer-drop-icon" aria-hidden="true"><FileJson class="h-5 w-5" /></span>
              <p class="st-transfer-drop-title">{{ t("拖入 JSON 文件，或点击选择文件") }}</p>
              <p class="st-transfer-drop-desc">{{ t("支持本页「批量导出」生成的 JSON 备份（最多 4 MB）") }}</p>
              <span class="st-transfer-drop-action">
                <Upload class="h-3.5 w-3.5" aria-hidden="true" />
                {{ t("选择 JSON 文件") }}
              </span>
              <input ref="importFileInput" id="remote-config-import-file" class="hidden" type="file" accept=".json,application/json" @change="onImportFileChange" />
            </div>
          </div>
          <div
            v-else-if="importSourceMode === 'paste'"
            key="paste"
            id="import-panel-paste"
            role="tabpanel"
            aria-labelledby="import-tab-paste"
            class="st-import-pick-panel"
          >
            <div class="st-import-paste">
              <label class="st-label" for="remote-config-import-paste">{{ t("粘贴规则配置 JSON") }}</label>
              <el-input
                id="remote-config-import-paste"
                v-model="importPasteText"
                type="textarea"
                :rows="10"
                class="mono st-import-textarea"
                spellcheck="false"
                :placeholder="t('粘贴规则配置 JSON')"
                :aria-label="t('规则配置 JSON')"
              />
              <p class="st-hint">{{ t("支持本页「批量导出」生成的 JSON 备份（最多 4 MB）") }}</p>
            </div>
          </div>
          <div
            v-else
            key="url"
            id="import-panel-url"
            role="tabpanel"
            aria-labelledby="import-tab-url"
            class="st-import-pick-panel"
          >
            <div class="st-import-paste">
              <label class="st-label" for="remote-config-import-url">{{ t("规则配置地址") }}</label>
              <el-input
                id="remote-config-import-url"
                v-model="importUrl"
                class="mono st-import-url-input"
                spellcheck="false"
                placeholder="https://example.com/subgate-remote-configs.json"
                :aria-label="t('规则配置导入地址')"
                @keyup.enter="loadImportFromUrl"
              >
                <template #prefix>
                  <Link2 class="h-3.5 w-3.5" />
                </template>
              </el-input>
              <p class="st-hint">
                {{ t("仅支持 Subgate 批量导出格式；可填写仓库主分支的静态规则文件地址，读取后会先进入预览。") }}
              </p>
            </div>
          </div>
          </TabPanelTransition>
          <p v-if="importError" class="st-field-error st-import-error" role="alert">{{ importError }}</p>
        </div>

        <template v-else>
          <p v-if="importGroups.length === 0" class="st-transfer-empty">{{ t("导入文件中没有可导入的规则配置") }}</p>
          <div v-else class="st-import-workspace">
            <div class="st-import-main">
              <section class="st-import-summary">
                <div class="st-import-summary-head">
                  <div class="min-w-0">
                    <p class="st-import-summary-eyebrow">{{ t("导入内容") }}</p>
                    <p class="st-import-summary-title">
                      {{ t("已选 {selected} 项 · 将导入 {imported} 项", { selected: importPlan.selected, imported: importPlan.imported }) }}
                    </p>
                  </div>
                  <div class="st-transfer-summary-actions">
                    <UiButton type="button" variant="quiet" size="sm" :disabled="importPlan.selectable === 0" @click="selectAllImport">{{ t("全选可导入") }}</UiButton>
                    <UiButton type="button" variant="ghost" size="sm" :disabled="importPlan.selected === 0" @click="clearImportSelection">{{ t("取消全选") }}</UiButton>
                  </div>
                </div>
                <div class="st-import-stats">
                  <span class="st-import-stat is-new" :class="{ 'is-zero': importPlan.newCount === 0 }">
                    <span>{{ t("新增") }}</span><strong>{{ importPlan.newCount }}</strong>
                  </span>
                  <span class="st-import-stat is-overwrite" :class="{ 'is-zero': importPlan.overwriteCount === 0 }">
                    <span>{{ t("覆盖已有项") }}</span><strong>{{ importPlan.overwriteCount }}</strong>
                  </span>
                  <span class="st-import-stat is-append" :class="{ 'is-zero': importPlan.appendCount === 0 }">
                    <span>{{ t("仍然追加重复项") }}</span><strong>{{ importPlan.appendCount }}</strong>
                  </span>
                  <span class="st-import-stat is-skip" :class="{ 'is-zero': importPlan.skipCount === 0 }">
                    <span>{{ t("跳过已有项") }}</span><strong>{{ importPlan.skipCount }}</strong>
                  </span>
                  <span v-if="importPlan.errors.size > 0" class="st-import-stat is-invalid">
                    <span>{{ t("不可导入") }}</span><strong>{{ importPlan.errors.size }}</strong>
                  </span>
                </div>
              </section>

              <div class="st-transfer-listbar">
                <div class="st-transfer-listbar-title">
                  <span>{{ t("分组与规则配置") }}</span>
                  <span class="st-transfer-listbar-meta">{{ t("{count} 个分组", { count: importGroups.length }) }}</span>
                </div>
                <div class="st-transfer-listbar-actions">
                  <UiButton type="button" variant="ghost" size="sm" @click="backToImportPick">
                    <ArrowLeft class="h-3.5 w-3.5" />
                    {{ t("重新选择") }}
                  </UiButton>
                  <UiButton type="button" variant="ghost" size="sm" @click="expandAllImport">{{ t("展开全部") }}</UiButton>
                  <UiButton type="button" variant="ghost" size="sm" @click="collapseAllImport">{{ t("收起全部") }}</UiButton>
                </div>
              </div>

              <div class="st-transfer-scroll st-import-groups">
                <article
                  v-for="group in importGroups"
                  :key="group.key"
                  class="st-transfer-card st-import-group"
                  :class="{
                    'is-selected': importGroupSelectedCount(group) > 0,
                    'is-expanded': group.expanded,
                  }"
                >
                  <header class="st-transfer-card-head">
                    <el-checkbox
                      :model-value="isImportGroupAll(group)"
                      :indeterminate="isImportGroupPartial(group)"
                      :disabled="importGroupSelectableItems(group).length === 0"
                      :aria-label="t('选择分组 {name}', { name: group.sourceGroup || t('未命名分组') })"
                      @change="(value: unknown) => toggleImportGroup(group, Boolean(value))"
                    />
                    <button
                      type="button"
                      class="st-transfer-card-toggle"
                      :aria-expanded="group.expanded"
                      @click="group.expanded = !group.expanded"
                    >
                      <span class="st-transfer-folder" aria-hidden="true"><Layers class="h-3.5 w-3.5" /></span>
                      <span class="st-transfer-card-name">{{ group.sourceGroup || t("未命名分组") }}</span>
                      <span class="st-transfer-card-count" :class="{ 'is-selected': importGroupSelectedCount(group) > 0 }">
                        {{ t("{selected} / {total} 项", { selected: importGroupSelectedCount(group), total: group.items.length }) }}
                      </span>
                      <ChevronDown class="st-transfer-card-chevron" :class="{ 'is-open': group.expanded }" aria-hidden="true" />
                    </button>
                  </header>
                  <div class="st-import-destination">
                    <div class="st-import-destination-row">
                      <span class="st-import-destination-label">
                        <FolderInput class="h-3.5 w-3.5" aria-hidden="true" />
                        {{ t("导入到") }}
                      </span>
                      <UiSelect
                        :model-value="group.destinationMode"
                        :options="importDestinationOptions(group)"
                        :aria-label="t('目标分组')"
                        @update:model-value="(value: string) => (group.destinationMode = value)"
                      />
                      <el-input
                        v-if="group.destinationMode === 'new'"
                        v-model="group.customDestination"
                        maxlength="40"
                        :placeholder="t('输入新分组名称')"
                        :aria-label="t('新分组名称')"
                      />
                    </div>
                    <p class="st-import-destination-hint" :class="{ 'is-error': !importDestinationValid(group) }">
                      {{ importDestinationHint(group) }}
                    </p>
                  </div>
                  <UiCollapse :open="group.expanded">
                    <ul class="st-transfer-items">
                      <li
                        v-for="item in group.items"
                        :key="item.key"
                        class="st-transfer-item st-import-item"
                        :class="{ 'is-invalid': Boolean(importItemError(item)), 'is-unselected': !item.selected && !importItemError(item) }"
                      >
                        <el-checkbox
                          :model-value="item.selected"
                          :disabled="Boolean(importItemError(item))"
                          :aria-label="t('选择 {label}', { label: item.label || t('未命名规则配置') })"
                          @change="(value: unknown) => toggleImportItem(item, Boolean(value))"
                        />
                        <div class="st-transfer-item-main">
                          <div class="st-transfer-item-title">
                            <span class="st-transfer-item-label">{{ item.label || t("未命名规则配置") }}</span>
                            <el-tag v-if="item.isDefault" class="st-pill st-pill--compact">{{ t("默认") }}</el-tag>
                            <span v-for="(tag, tagIndex) in item.tags" :key="tagIndex" class="st-rc-tag" :style="tagStyle(tag.color)">{{ tag.text }}</span>
                          </div>
                          <p
                            v-if="internalRuleId(item.url)"
                            class="st-transfer-item-url"
                            :title="t('内部规则引用，不对外暴露地址')"
                          >
                            {{ t("内部规则引用 · {id}", { id: internalRuleId(item.url) }) }}
                          </p>
                          <p v-else class="st-transfer-item-url mono">{{ item.url || t("未填写地址") }}</p>
                          <p v-if="importItemError(item)" class="st-field-error st-transfer-item-error" role="alert">{{ importItemError(item) }}</p>
                        </div>
                        <span
                          v-if="importItemAction(item) !== 'unselected'"
                          class="st-import-status"
                          :class="importActionClass(importItemAction(item))"
                        >
                          {{ importActionLabel(importItemAction(item)) }}
                        </span>
                      </li>
                    </ul>
                  </UiCollapse>
                </article>
              </div>
            </div>

            <aside class="st-import-side">
              <section class="st-import-side-card">
                <header class="st-import-side-card-head">
                  <h4>{{ t("重复项处理") }}</h4>
                  <p>{{ t("同分组且同地址的规则配置视为重复项") }}</p>
                </header>
                <div class="st-import-radio-list">
                  <label class="st-import-radio" :class="{ 'is-checked': importConflictMode === 'skip' }">
                    <input v-model="importConflictMode" type="radio" value="skip" />
                    <span class="st-import-radio-copy">
                      <span class="st-import-radio-title">{{ t("跳过已有项") }}</span>
                      <span class="st-import-radio-desc">{{ t("同分组同地址的项保持不变") }}</span>
                    </span>
                  </label>
                  <label class="st-import-radio" :class="{ 'is-checked': importConflictMode === 'overwrite' }">
                    <input v-model="importConflictMode" type="radio" value="overwrite" />
                    <span class="st-import-radio-copy">
                      <span class="st-import-radio-title">{{ t("覆盖已有项") }}</span>
                      <span class="st-import-radio-desc">{{ t("更新名称、标签与默认标记") }}</span>
                    </span>
                  </label>
                  <label class="st-import-radio" :class="{ 'is-checked': importConflictMode === 'append' }">
                    <input v-model="importConflictMode" type="radio" value="append" />
                    <span class="st-import-radio-copy">
                      <span class="st-import-radio-title">{{ t("仍然追加重复项") }}</span>
                      <span class="st-import-radio-desc">{{ t("作为重复项新增一条规则配置") }}</span>
                    </span>
                  </label>
                </div>
              </section>
              <label class="st-import-side-card st-import-default-option">
                <input v-model="importApplyDefault" type="checkbox" />
                <span class="st-import-radio-copy">
                  <strong>{{ t("应用导入文件中的默认标记") }}</strong>
                  <small>{{ t("仅保留一个默认项；取消勾选时保留现有默认规则配置。") }}</small>
                </span>
              </label>
              <div class="st-import-capacity" :class="{ 'is-error': importPlan.projected > REMOTE_CONFIG_MAX_ITEMS }">
                <div class="st-import-capacity-row">
                  <span class="st-import-capacity-label">{{ t("导入后总数") }}</span>
                  <span class="st-import-capacity-value">{{ importPlan.projected }} / {{ REMOTE_CONFIG_MAX_ITEMS }}</span>
                </div>
                <p v-if="importPlan.projected > REMOTE_CONFIG_MAX_ITEMS" class="st-field-error" role="alert">
                  {{ t("导入后将超过最多 {count} 项（当前 {current} 项，预计 {projected} 项），请减少选中项或使用跳过/覆盖。", { count: REMOTE_CONFIG_MAX_ITEMS, current: form.remoteConfigs.length, projected: importPlan.projected }) }}
                </p>
                <p v-else class="st-hint !m-0">{{ t("当前 {current} 项，将新增 {added} 项", { current: form.remoteConfigs.length, added: importPlan.added }) }}</p>
              </div>
            </aside>
          </div>
        </template>
      </div>
      <template #footer>
        <template v-if="importStep === 'pick'">
          <span class="st-transfer-foot-summary">
            {{
              importSourceMode === "file"
                ? t("选择文件后自动解析预览，不会直接修改规则配置。")
                : importSourceMode === "url"
                  ? t("读取地址后会先进入预览，不会直接修改规则配置。")
                  : t("解析后将先进入预览，不会直接修改规则配置。")
            }}
          </span>
          <UiButton type="button" variant="quiet" size="sm" @click="closeImportDialog">{{ t("取消") }}</UiButton>
          <UiButton v-if="importSourceMode === 'paste'" type="button" variant="primary" size="sm" :disabled="!importPasteText.trim()" @click="parseImportText">
            {{ t("解析并预览") }}
          </UiButton>
          <UiButton
            v-else-if="importSourceMode === 'url'"
            type="button"
            variant="primary"
            size="sm"
            :loading="importUrlLoading"
            :disabled="!importUrl.trim() || importUrlLoading"
            @click="loadImportFromUrl"
          >
            <Link2 class="h-3.5 w-3.5" />
            {{ t("读取并解析") }}
          </UiButton>
          <UiButton v-else type="button" variant="primary" size="sm" @click="triggerImportFile">
            <Upload class="h-3.5 w-3.5" />
            {{ t("选择 JSON 文件") }}
          </UiButton>
        </template>
        <template v-else>
          <span class="st-transfer-foot-summary">
            {{ t("导入后先写入草稿，保存后生效") }}
          </span>
          <UiButton type="button" variant="quiet" size="sm" @click="closeImportDialog">{{ t("取消") }}</UiButton>
          <UiButton
            type="button"
            variant="primary"
            size="sm"
            :disabled="importPlan.imported <= 0 || importPlan.projected > REMOTE_CONFIG_MAX_ITEMS"
            @click="applyImport"
          >
            {{ t("导入选中项（{count}）", { count: importPlan.imported }) }}
          </UiButton>
        </template>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="pendingDelete?.kind === 'group' ? t('删除分组') : t('删除规则配置')"
      :message="pendingDeleteMessage"
      :confirm-label="pendingDelete?.kind === 'group' ? t('删除分组') : t('删除规则配置')"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />

    <RuleInspectReportDialog
      v-model:open="inspectReportOpen"
      :report="inspectReport"
      variant="admin"
      @fork="handleInspectFork"
    />
  </div>
</template>

<style scoped>
.st-public-section {
  overflow: hidden;
}
.st-public-section > .st-public-section-head {
  flex-wrap: wrap;
  gap: 12px;
  padding: 14px 16px;
}
.st-public-section-head .st-head-icon {
  width: 32px;
  height: 32px;
  border-radius: 9px;
}
.st-public-section-heading {
  flex: 1 1 240px;
  min-width: 0;
}
.st-public-section-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.st-public-section-heading h3 {
  margin: 0;
  color: var(--st-zone-ink, var(--st-ink));
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
  letter-spacing: -0.01em;
}
.st-public-section-heading p {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
}
.st-public-section > .st-public-section-body {
  padding: 14px 16px;
}
.st-more-settings {
  overflow: hidden;
}
.st-more-settings-head {
  flex-wrap: wrap;
  gap: 12px;
  padding: 14px 16px;
}
.st-more-settings-title {
  flex: 1 1 240px;
}
.st-more-settings-status {
  flex: none;
  font-weight: 600;
}
.st-more-settings-toggle.el-button.st-btn {
  flex: none;
  min-height: 34px;
  padding: 0 14px;
  border-radius: 999px;
}
.st-more-settings-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 12px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}
.st-more-block {
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}
.st-more-block-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
}
.st-more-block-head .st-head-icon {
  width: 26px;
  height: 26px;
  border-radius: 8px;
}
.st-more-block-head h4 {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
}
.st-more-block-desc {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.55;
}
.st-more-block-body {
  margin-top: 12px;
}
.st-public-base-field {
  margin-top: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  transition:
    border-color 240ms var(--st-ease),
    box-shadow 240ms var(--st-ease);
}
.st-public-base-field.is-spotlight {
  border-color: var(--st-brand-line);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.st-more-switches {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 300px), 1fr));
  gap: 10px;
  margin-top: 14px;
}
.st-service-card {
  --service-accent: var(--st-brand);
  display: flex;
  flex-direction: column;
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease);
}
.st-service-card--convert { --service-accent: var(--st-ok); }
.st-service-card--short { --service-accent: var(--st-warn); }
.st-service-card--agg { --service-accent: var(--st-violet); }
@media (hover: hover) and (pointer: fine) {
  .st-service-card:hover {
    border-color: color-mix(in srgb, var(--service-accent) 35%, var(--st-line));
  }
}
.st-service-card.is-off {
  background: var(--st-bg);
}
.st-service-card.has-warning {
  border-color: color-mix(in srgb, var(--st-warn) 42%, var(--st-line));
}
.st-service-card-main {
  display: flex;
  flex: 1 1 auto;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
}
.st-service-card-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 9px;
  background: color-mix(in srgb, var(--service-accent) 13%, var(--st-bg-soft));
  color: var(--service-accent);
  transition:
    background var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-service-card.is-off .st-service-card-icon {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-service-card-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
}
.st-service-card.is-off .st-service-card-title {
  color: var(--st-ink-2);
}
.st-service-card-desc {
  margin: 4px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
}
.st-service-card-warn {
  margin: 6px 0 0;
  color: var(--st-warn);
  font-size: 11px;
  line-height: 1.45;
}
.st-service-card-note {
  margin: 6px 0 0;
  color: var(--st-brand-text);
  font-size: 11px;
  line-height: 1.45;
}
.st-service-relation-note {
  margin: 0 0 10px;
  padding: 9px 11px;
  border: 1px dashed var(--st-line-2);
  border-radius: 9px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.6;
}
.st-service-card-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: auto;
  padding-top: 12px;
  border-top: 1px dashed var(--st-line);
}
.st-service-chips {
  display: flex;
  flex: 1 1 auto;
  flex-wrap: wrap;
  gap: 4px;
  min-width: 0;
}
.st-service-chip {
  padding: 1px 6px;
  border: 1px solid var(--st-line);
  border-radius: 5px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10.5px;
  line-height: 1.55;
}
.st-service-card.is-off .st-service-chip {
  background: var(--st-bg-soft);
  opacity: 0.8;
}
.st-inline-switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-top: 14px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.st-inline-switch-row + .st-hint {
  margin-top: 10px;
}.st-brand-editor {
  display: grid;
  grid-template-columns: minmax(0, 1.05fr) minmax(0, 0.95fr);
  gap: 14px;
  align-items: stretch;
}
.st-brand-editor-preview {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 16px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 22%, var(--st-line));
  border-radius: 12px;
  background:
    radial-gradient(circle at 100% 0%, color-mix(in srgb, var(--st-teal-soft) 55%, transparent) 0, transparent 58%),
    var(--st-bg-soft);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-brand-editor-preview.is-dragging {
  border-color: var(--st-brand-line);
  box-shadow: 0 0 0 2px var(--st-brand-soft);
}
.st-brand-panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}
.st-brand-panel-title {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 650;
  letter-spacing: 0.02em;
  line-height: 1.4;
}
.st-brand-panel-badge {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 5px;
  height: 22px;
  padding: 0 8px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 26%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg) 72%, var(--st-teal-soft));
  color: var(--st-teal);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
}
.st-brand-panel-dot {
  width: 5px;
  height: 5px;
  border-radius: 999px;
  background: var(--st-teal);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--st-teal) 16%, transparent);
}
.st-brand-dropzone {
  display: flex;
  flex: 1;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 56px;
  padding: 10px 12px;
  border: 1px dashed color-mix(in srgb, var(--st-teal) 26%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg) 55%, transparent);
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
  text-align: center;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-brand-dropzone.is-active {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 55%, transparent);
  color: var(--st-brand-text);
}
.st-brand-spec {
  margin: 0;
  padding-top: 10px;
  border-top: 1px dashed color-mix(in srgb, var(--st-teal) 18%, var(--st-line));
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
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
@media (hover: hover) and (pointer: fine) {
  .st-brand-avatar:hover:not(:disabled) {
    box-shadow:
      0 0 0 1px var(--st-brand-line),
      0 0 0 3px var(--st-brand-soft);
  }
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
.st-brand-avatar:focus-visible .st-brand-avatar-mask,
.st-brand-avatar.is-processing .st-brand-avatar-mask,
.st-brand-editor-preview.is-dragging .st-brand-avatar-mask {
  opacity: 1;
}
@media (hover: hover) and (pointer: fine) {
  .st-brand-avatar:hover:not(:disabled) .st-brand-avatar-mask {
    opacity: 1;
  }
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
@media (hover: hover) and (pointer: fine) {
  .st-brand-avatar-reset:hover:not(:disabled) {
    color: var(--st-brand-text);
  }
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
  justify-content: space-between;
  gap: 14px;
  min-width: 0;
  padding: 16px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}
.st-brand-field {
  display: flex;
  flex-direction: column;
  min-width: 0;
}
.st-brand-field .st-hint {
  margin-bottom: 0;
}
.st-brand-scope {
  padding-top: 12px;
  border-top: 1px solid var(--st-line);
}
.st-brand-scope-title {
  margin: 0 0 8px;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 650;
  letter-spacing: 0.02em;
  line-height: 1.4;
}
.st-brand-scope-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.st-brand-scope-list li {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
}
.st-brand-scope-list li::before {
  content: "";
  width: 5px;
  height: 5px;
  border-radius: 999px;
  background: var(--st-teal);
}

.st-remote-head {
  flex-wrap: wrap;
  gap: 12px;
}
.st-remote-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-remote-search {
  width: 220px;
}
.st-remote-toolbar :deep(.st-btn) {
  min-height: 34px;
}
.st-rc-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.st-rc-default-banner {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 7px;
  min-width: 0;
  padding: 8px 11px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 24%, var(--st-line));
  border-radius: 10px;
  background: linear-gradient(90deg, color-mix(in srgb, var(--st-teal-soft) 55%, var(--st-bg)) 0%, var(--st-bg-soft) 70%);
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.45;
}
.st-rc-default-icon {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 24px;
  height: 24px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 24%, transparent);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-teal);
}
.st-rc-default-caption {
  flex: none;
  color: var(--st-ink-2);
  font-weight: 600;
  white-space: nowrap;
}
.st-rc-default-banner .st-pill {
  flex: 0 1 auto;
  max-width: 160px;
  overflow: hidden;
}
.st-rc-default-banner :deep(.el-tag__content) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-rc-default-label {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  color: var(--st-ink);
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-rc-issue-pill {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 8px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 32%, var(--st-line));
  border-radius: 999px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
  font-family: var(--st-font-display);
  font-size: 10.5px;
  font-weight: 650;
  line-height: 1;
  white-space: nowrap;
}
.st-rc-issue-pill.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 34%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-rc-issue-banner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 12px;
  padding: 10px 12px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 30%, var(--st-line));
  border-radius: 11px;
  background: linear-gradient(90deg, color-mix(in srgb, var(--st-warn-soft) 60%, var(--st-bg)) 0%, var(--st-bg-soft) 75%);
}
.st-rc-issue-banner.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
  background: linear-gradient(90deg, color-mix(in srgb, var(--st-danger-soft) 65%, var(--st-bg)) 0%, var(--st-bg-soft) 75%);
}
.st-rc-issue-banner-icon {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 24%, transparent);
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-bg) 82%, var(--st-warn-soft));
  color: var(--st-warn);
}
.st-rc-issue-banner.is-error .st-rc-issue-banner-icon {
  border-color: color-mix(in srgb, var(--st-danger) 24%, transparent);
  background: color-mix(in srgb, var(--st-bg) 82%, var(--st-danger-soft));
  color: var(--st-danger);
}
.st-rc-issue-banner-copy {
  flex: 1 1 260px;
  min-width: 0;
}
.st-rc-issue-banner-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 12.5px;
  font-weight: 650;
  line-height: 1.4;
}
.st-rc-issue-banner-desc {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
.st-rc-issue-banner-action.el-button.st-btn {
  flex: none;
  min-height: 32px;
  padding: 0 10px;
  border-color: color-mix(in srgb, var(--st-warn) 30%, var(--st-line));
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-weight: 600;
}
.st-rc-issue-banner.is-error .st-rc-issue-banner-action.el-button.st-btn {
  border-color: color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  color: var(--st-danger);
}
@media (hover: hover) and (pointer: fine) {
  .st-rc-issue-banner-action.el-button.st-btn:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--st-warn) 48%, var(--st-line));
    background: var(--st-bg);
    color: var(--st-warn);
  }
  .st-rc-issue-banner.is-error .st-rc-issue-banner-action.el-button.st-btn:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--st-danger) 48%, var(--st-line));
    color: var(--st-danger);
  }
}
.st-rc-group-issue {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 2px;
  height: 18px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 700;
  line-height: 1;
}
.st-rc-group-issue.is-error {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-rc-group-issue svg {
  width: 11px;
  height: 11px;
}
.st-rc-layout {
  display: grid;
  grid-template-columns: minmax(160px, 200px) minmax(0, 1fr);
  gap: 10px;
  align-items: stretch;
  min-width: 0;
  height: clamp(480px, calc(100dvh - 280px), 720px);
}
.st-rc-groups {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  min-height: 0;
  height: 100%;
  padding: 5px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-rc-group-btn {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  box-sizing: border-box;
  width: 100%;
  min-height: 34px;
  margin: 0;
  padding: 6px 8px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  font-family: var(--st-font-body);
  font-size: 12px;
  font-weight: 500;
  line-height: 1.35;
  text-align: left;
  white-space: normal;
  cursor: pointer;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    opacity var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-rc-group-btn:hover {
    border-color: var(--st-line);
    background: var(--st-bg);
    color: var(--st-ink);
  }
}
.st-rc-group-btn.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}
.st-rc-group-btn.is-drag-ghost {
  opacity: 0.34;
  border-style: dashed;
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 6%, var(--st-bg));
  filter: saturate(0.65);
}
.st-rc-group-btn:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
.st-rc-drag-handle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 24px;
  height: 24px;
  margin-left: -4px;
  margin-top: -1px;
  border-radius: var(--st-r-sm);
  color: var(--st-ink-3);
  cursor: grab;
  touch-action: none;
}
.st-rc-drag-handle:hover {
  background: var(--st-bg-sink);
  color: var(--st-ink);
}
.st-rc-drag-handle:active {
  cursor: grabbing;
}
.st-rc-drag-handle--group {
  width: 20px;
  height: 20px;
  margin-left: -3px;
  margin-top: 0;
}
.st-rc-group-btn__name {
  min-width: 0;
  overflow: hidden;
  font-size: 12px;
  line-height: 1.35;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-rc-group-btn__meta {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  margin-left: auto;
}
.st-rc-default-star {
  width: 12px;
  height: 12px;
  flex: none;
  color: var(--st-brand-text);
}
.st-rc-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  padding: 1px 6px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-ink-3) 12%, transparent);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}
.st-rc-group-btn.is-active .st-rc-count {
  background: color-mix(in srgb, var(--st-brand) 16%, transparent);
  color: var(--st-brand-text);
}
.st-rc-groups-empty {
  margin: 0;
  padding: 10px 8px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
  text-align: center;
}
.st-rc-panel {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-rc-panel-head {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 62%, var(--st-bg));
}
.st-rc-panel-title {
  min-width: 0;
}
.st-rc-panel-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 8px;
  min-width: 0;
}
.st-rc-panel-issue {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 21px;
  padding: 0 7px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 28%, var(--st-line));
  border-radius: 999px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
  font-size: 10.5px;
  font-weight: 650;
  line-height: 1;
  white-space: nowrap;
}
.st-rc-panel-issue.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-rc-panel-title h4 {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.st-rc-panel-title p {
  margin: 1px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}
.st-rc-panel-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
}
.st-rc-items {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-height: 0;
  margin: 0;
  padding: 0;
  list-style: none;
}
.st-rc-item {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding: 8px 12px;
  transition: opacity var(--st-t-fast) var(--st-ease), background-color var(--st-t-fast) var(--st-ease);
}
.st-rc-item + .st-rc-item {
  border-top: 1px solid var(--st-line);
}
.st-rc-item.is-drag-ghost {
  opacity: 0.34;
  outline: 1px dashed var(--st-brand-line);
  outline-offset: -2px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-brand) 6%, var(--st-bg));
  filter: saturate(0.65);
}
.st-rc-item-head {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  flex: 1 1 240px;
  min-width: 0;
}
.st-rc-item-main {
  flex: 1 1 0%;
  min-width: 0;
}
.st-rc-item-title {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 5px;
  min-width: 0;
  overflow: hidden;
}
.st-rc-item-name {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-rc-item-url {
  margin: 2px 0 0;
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-rc-item {
  position: relative;
}
.st-rc-item.has-issue {
  background: color-mix(in srgb, var(--st-warn-soft) 30%, transparent);
}
.st-rc-item.has-error {
  background: color-mix(in srgb, var(--st-danger-soft) 45%, transparent);
}
.st-rc-item.has-issue::before {
  content: "";
  position: absolute;
  top: 9px;
  bottom: 9px;
  left: 0;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--st-warn);
}
.st-rc-item.has-error::before {
  background: var(--st-danger);
}
.st-rc-item-issues {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin: 6px 0 0;
  padding: 0;
  list-style: none;
}
.st-rc-item-issue {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 4px 6px;
  padding: 5px 8px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 24%, var(--st-line));
  border-radius: 7px;
  background: color-mix(in srgb, var(--st-warn-soft) 48%, var(--st-bg));
  color: var(--st-warn);
  font-size: 11px;
  line-height: 1.45;
}
.st-rc-item-issue.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 24%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 52%, var(--st-bg));
  color: var(--st-danger);
}
.st-rc-item-issue > svg {
  margin-top: 2px;
}
.st-rc-item-issue-badge {
  flex: none;
  color: inherit;
  font-family: var(--st-font-display);
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.01em;
  line-height: 1.55;
}
.st-rc-item-issue-badge::after {
  content: "·";
  margin-left: 4px;
  opacity: 0.65;
}
.st-rc-item-issue-text {
  flex: 1 1 220px;
  min-width: 0;
  color: var(--st-ink-2);
  overflow-wrap: anywhere;
}
.st-rc-item-issue.is-error .st-rc-item-issue-text {
  color: var(--st-ink);
}
.st-rc-item-actions {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 3px;
}
.st-rc-default-tag {
  flex: none;
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-rc-tag {
  display: inline-flex;
  flex: none;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  font-family: var(--st-font-display);
  font-size: 10.5px;
  font-weight: 650;
  line-height: 1;
  letter-spacing: 0.01em;
  white-space: nowrap;
}
.st-tag-palette-editor {
  display: grid;
  gap: 14px;
  min-width: 0;
}
.st-tag-palette-grid {
  display: grid;
  grid-template-columns: repeat(5, 46px);
  justify-content: center;
  gap: 16px;
  padding: 8px 0 2px;
}
.st-tag-palette-chip {
  position: relative;
  flex: none;
  width: 46px;
  height: 46px;
}
.st-tag-palette-swatch {
  position: relative;
  display: grid;
  place-items: center;
  width: 46px;
  height: 46px;
  border: 0;
  border-radius: 12px;
  background: var(--swatch-color);
  box-shadow: inset 0 0 0 1px rgba(15, 23, 42, 0.16);
  cursor: pointer;
  transition:
    transform 120ms var(--st-ease),
    box-shadow 120ms var(--st-ease);
}
.st-tag-palette-swatch:focus-within {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-tag-palette-color {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  padding: 0;
  border: 0;
  opacity: 0;
  cursor: pointer;
}
.st-tag-palette-dot {
  display: none;
}
.st-tag-palette-remove {
  position: absolute;
  top: -6px;
  right: -6px;
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  box-shadow: var(--st-shadow-1);
  cursor: pointer;
  transition:
    background-color 120ms var(--st-ease),
    border-color 120ms var(--st-ease),
    color 120ms var(--st-ease);
}
.st-tag-palette-remove:disabled {
  opacity: 0.42;
  cursor: not-allowed;
}
.st-tag-palette-remove:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
.st-tag-palette-remove:active:not(:disabled) {
  border-color: transparent;
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-tag-palette-add {
  display: grid;
  flex: none;
  place-items: center;
  width: 46px;
  height: 46px;
  padding: 0;
  border: 1px dashed var(--st-line-2);
  border-radius: 12px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  cursor: pointer;
  transition:
    background-color 120ms var(--st-ease),
    border-color 120ms var(--st-ease),
    color 120ms var(--st-ease);
}
.st-tag-palette-add:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-tag-palette-add:active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
@media (hover: hover) and (pointer: fine) {
  .st-tag-palette-swatch:hover {
    transform: translateY(-1px);
    box-shadow:
      inset 0 0 0 1px rgba(15, 23, 42, 0.16),
      0 4px 10px -4px rgba(15, 23, 42, 0.28);
  }
  .st-tag-palette-remove:hover:not(:disabled) {
    border-color: transparent;
    background: var(--st-danger-soft);
    color: var(--st-danger);
  }
  .st-tag-palette-add:hover {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
}
.st-tag-palette-meta {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12.5px;
  line-height: 1.5;
  text-align: center;
}
/* Rule-config editor form controls: unified height, softer borders and one surface hierarchy */
.st-rc-editor :deep(.el-input__wrapper),
.st-rc-editor :deep(.el-select__wrapper) {
  min-height: 36px;
  border-radius: 9px;
  background: var(--st-bg);
  box-shadow: 0 0 0 1px var(--st-line) inset;
  transition:
    box-shadow 140ms var(--st-ease),
    background-color 140ms var(--st-ease);
}
.st-rc-editor :deep(.el-select__wrapper) {
  padding-right: 8px;
}
.st-rc-editor :deep(.el-input__inner) {
  height: 34px;
  font-size: 13px;
}
.st-rc-editor :deep(.el-select__selected-item),
.st-rc-editor :deep(.el-select__placeholder) {
  font-size: 13px;
}
.st-rc-editor :deep(.el-input__wrapper),
.st-rc-editor :deep(.el-textarea__inner) {
  padding-left: 11px;
  padding-right: 11px;
}
.st-rc-editor :deep(.el-input--suffix .el-input__wrapper) {
  padding-right: 6px;
}
@media (hover: hover) and (pointer: fine) {
  .st-rc-editor :deep(.el-input__wrapper:hover),
  .st-rc-editor :deep(.el-select__wrapper:hover) {
    box-shadow: 0 0 0 1px var(--st-line-2) inset;
  }
}
.st-rc-editor :deep(.el-input__wrapper.is-focus),
.st-rc-editor :deep(.el-select__wrapper.is-focused) {
  box-shadow:
    0 0 0 1px var(--st-brand) inset,
    0 0 0 3px var(--st-brand-soft);
}
.st-rc-editor :deep(.el-input.is-disabled .el-input__wrapper) {
  background: var(--st-bg-soft);
  box-shadow: 0 0 0 1px var(--st-line) inset;
}
.st-rc-editor :deep(.el-input.is-disabled .el-input__inner) {
  color: var(--st-ink-2);
  -webkit-text-fill-color: var(--st-ink-2);
  cursor: default;
}
.st-rc-tag-editor {
  display: grid;
  gap: 12px;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-rc-tag-editor-head {
  display: grid;
  gap: 3px;
}
.st-rc-tag-editor-head .st-label {
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
}
.st-rc-tag-editor-head .st-hint {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.55;
}
.st-rc-tag-rows {
  display: grid;
  gap: 10px;
}
.st-rc-tag-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.st-rc-tag-row .el-input {
  flex: 1 1 auto;
  min-width: 0;
}
.st-rc-tag-row .el-input__wrapper {
  padding-left: 10px;
  padding-right: 6px;
}
.st-rc-tag-add.el-button.st-btn {
  width: 100%;
  height: 36px;
  gap: 6px;
  border: 1px dashed var(--st-line-2);
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-weight: 550;
}
.st-rc-tag-add.el-button.st-btn:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-rc-tag-add.el-button.st-btn:active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-rc-tag-remove {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 36px;
  padding: 0 10px;
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  cursor: pointer;
  transition:
    background-color 120ms var(--st-ease),
    border-color 120ms var(--st-ease),
    color 120ms var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-rc-tag-add.el-button.st-btn:hover,
  .st-rc-tag-add.el-button.st-btn:focus {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
  .st-rc-tag-remove:hover:not(:disabled) {
    border-color: transparent;
    background: var(--st-danger-soft);
    color: var(--st-danger);
  }
}
.st-rc-tag-add.el-button.st-btn:disabled {
  background: var(--st-bg);
  opacity: 0.48;
}
.st-rc-tag-remove:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
.st-rc-tag-remove:active:not(:disabled) {
  border-color: transparent;
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-rc-tag-remove:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}
.st-rc-panel-empty {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 0;
  overflow-y: auto;
  padding: 20px 16px;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
  text-align: center;
}
.st-rc-panel-empty p {
  margin: 0;
}
.st-rc-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-width: 0;
  padding: 26px 16px;
  border: 1px dashed var(--st-line-2);
  border-radius: 12px;
  background: var(--st-bg-soft);
  text-align: center;
}
.st-rc-layout > .st-rc-empty {
  height: 100%;
  min-height: 0;
  overflow-y: auto;
}
.st-rc-empty--global {
  padding: 34px 16px;
}
.st-rc-empty-icon {
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: 12px;
  background: var(--st-bg);
  color: var(--st-brand-text);
  box-shadow: 0 0 0 1px var(--st-line);
}
.st-rc-empty-title {
  margin: 4px 0 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
}
.st-rc-empty-desc {
  margin: 0;
  max-width: 360px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.55;
}

.st-transfer-dialog-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 34px;
  height: 34px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-brand-text);
}
.st-transfer-dialog-icon--import {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}
.st-transfer-dialog-icon--export {
  border-color: color-mix(in srgb, var(--st-teal) 30%, transparent);
  background: var(--st-teal-soft);
  color: var(--st-teal);
}
.st-transfer-shell {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-transfer-empty {
  margin: 0;
  padding: 26px 12px;
  border: 1px dashed var(--st-line-2);
  border-radius: 12px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 12px;
  text-align: center;
}
.st-transfer-steps {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.st-transfer-step {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.4;
  white-space: nowrap;
}
.st-transfer-step-index {
  display: grid;
  flex: none;
  place-items: center;
  width: 22px;
  height: 22px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 700;
  line-height: 1;
}
.st-transfer-step.is-active {
  color: var(--st-ink);
}
.st-transfer-step.is-active .st-transfer-step-index {
  border-color: var(--st-brand);
  background: var(--st-brand);
  color: var(--st-brand-ink);
}
.st-transfer-step.is-done {
  color: var(--st-ink-2);
}
.st-transfer-step.is-done .st-transfer-step-index {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-transfer-step-line {
  flex: 0 1 42px;
  min-width: 16px;
  height: 1px;
  background: var(--st-line);
}
.st-transfer-summary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-transfer-summary-main {
  display: flex;
  flex: 1 1 320px;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 16px;
  min-width: 0;
}
.st-transfer-stat {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.st-transfer-stat-label {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.35;
}
.st-transfer-stat-value {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 18px;
  font-weight: 700;
  line-height: 1.15;
  letter-spacing: -0.01em;
}
.st-transfer-stat-value small {
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 500;
}
.st-transfer-stat-divider {
  width: 1px;
  height: 28px;
  background: var(--st-line);
}
.st-transfer-summary-note {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.45;
}
.st-transfer-summary-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
}
.st-transfer-listbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  min-width: 0;
  padding: 0 2px;
}
.st-transfer-listbar-title {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 4px 8px;
  min-width: 0;
}
.st-transfer-listbar-title > span:first-child {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 650;
  line-height: 1.4;
}
.st-transfer-listbar-meta {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}
.st-transfer-listbar-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px;
}
.st-transfer-listbar-actions :deep(.st-btn) {
  height: 28px;
  min-height: 28px;
  padding: 0 8px;
  border-color: transparent;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 550;
}
@media (hover: hover) and (pointer: fine) {
  .st-transfer-listbar-actions :deep(.st-btn:hover:not(:disabled)) {
    border-color: var(--st-line);
    background: var(--st-bg-soft);
    color: var(--st-ink);
  }
}
.st-transfer-scroll {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  overflow-y: auto;
  padding-right: 2px;
}
.st-transfer-shell--export .st-transfer-scroll {
  max-height: clamp(260px, 46dvh, 480px);
}
.st-transfer-card {
  flex: none;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
.st-transfer-card.is-selected {
  border-color: color-mix(in srgb, var(--st-brand-line) 75%, var(--st-line));
}
.st-transfer-card.is-expanded {
  box-shadow: var(--st-shadow-1);
}
.st-transfer-card-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 7px 10px 7px 12px;
  background: color-mix(in srgb, var(--st-bg-soft) 66%, var(--st-bg));
}
.st-transfer-card.is-expanded .st-transfer-card-head {
  border-bottom: 1px solid var(--st-line);
}
.st-transfer-card-head :deep(.el-checkbox) {
  flex: none;
  height: 30px;
  margin-right: 0;
}
.st-transfer-card-toggle {
  display: flex;
  flex: 1 1 auto;
  align-items: center;
  gap: 8px;
  min-width: 0;
  min-height: 36px;
  padding: 0;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.st-transfer-card-toggle:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-transfer-folder {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-brand-text);
}
.st-transfer-card-name {
  flex: 1 1 auto;
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.35;
}
.st-transfer-card-count {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  min-width: 46px;
  height: 23px;
  padding: 0 8px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-ink-3) 11%, transparent);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
}
.st-transfer-card-count.is-selected {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-transfer-card-chevron {
  flex: none;
  width: 16px;
  height: 16px;
  color: var(--st-ink-3);
  transition:
    transform 180ms var(--st-ease),
    color 180ms var(--st-ease);
}
.st-transfer-card-chevron.is-open {
  transform: rotate(180deg);
  color: var(--st-ink-2);
}
.st-transfer-items {
  margin: 0;
  padding: 0;
  background: var(--st-bg);
  list-style: none;
}
.st-transfer-item {
  display: flex;
  align-items: flex-start;
  gap: 9px;
  min-width: 0;
  padding: 10px 12px;
  border-top: 1px solid var(--st-line);
  transition: background-color var(--st-t-fast) var(--st-ease);
}
.st-transfer-item:first-child {
  border-top: 0;
}
.st-transfer-item.is-unselected {
  background: color-mix(in srgb, var(--st-bg-soft) 45%, transparent);
}
.st-transfer-item.is-unselected .st-transfer-item-main {
  opacity: 0.62;
}
.st-transfer-item.is-invalid {
  background: color-mix(in srgb, var(--st-danger) 6%, transparent);
}
.st-transfer-item > :deep(.el-checkbox) {
  flex: none;
  height: 24px;
  margin-right: 0;
}
.st-transfer-item-main {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.st-transfer-item-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 6px;
  min-width: 0;
}
.st-transfer-item-label {
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
}
.st-transfer-item-url {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
.st-transfer-item-error {
  margin: 0;
  font-size: 11px;
}
.st-import-status {
  display: inline-flex;
  flex: none;
  align-self: flex-start;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-family: var(--st-font-display);
  font-size: 10.5px;
  font-weight: 650;
  line-height: 1;
  white-space: nowrap;
}
.st-import-status.is-new {
  border-color: color-mix(in srgb, var(--st-ok) 28%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-import-status.is-overwrite {
  border-color: color-mix(in srgb, var(--st-warn) 28%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-import-status.is-append {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-import-status.is-skip {
  border-style: dashed;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-import-status.is-invalid {
  border-color: color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-import-summary {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-import-summary-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px 10px;
  min-width: 0;
}
.st-import-summary-eyebrow {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.35;
}
.st-import-summary-title {
  margin: 2px 0 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
}
.st-import-stats {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.st-import-stat {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 25px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
}
.st-import-stat strong {
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 700;
}
.st-import-stat.is-new {
  border-color: color-mix(in srgb, var(--st-ok) 26%, var(--st-line));
  background: color-mix(in srgb, var(--st-ok-soft) 55%, var(--st-bg));
  color: var(--st-ok);
}
.st-import-stat.is-overwrite {
  border-color: color-mix(in srgb, var(--st-warn) 26%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn-soft) 55%, var(--st-bg));
  color: var(--st-warn);
}
.st-import-stat.is-append {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 55%, var(--st-bg));
  color: var(--st-brand-text);
}
.st-import-stat.is-skip {
  background: color-mix(in srgb, var(--st-bg-soft) 70%, var(--st-bg));
  color: var(--st-ink-3);
}
.st-import-stat.is-invalid {
  border-color: color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 60%, var(--st-bg));
  color: var(--st-danger);
}
.st-import-stat.is-zero {
  opacity: 0.55;
}
.st-import-workspace {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 252px;
  gap: 12px;
  height: clamp(380px, 58dvh, 560px);
  min-width: 0;
}
.st-import-main {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
}
.st-import-main .st-transfer-scroll {
  flex: 1 1 auto;
  min-height: 0;
}
.st-import-side {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  padding-right: 1px;
}
.st-import-side-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-import-side-card-head h4 {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 12.5px;
  font-weight: 650;
  line-height: 1.4;
}
.st-import-side-card-head p {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.st-import-radio-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.st-import-radio {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 8px 9px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-import-radio.is-checked {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 58%, var(--st-bg));
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--st-brand-line) 60%, transparent);
}
.st-import-radio input {
  flex: none;
  width: 15px;
  height: 15px;
  margin-top: 2px;
  accent-color: var(--st-brand);
}
.st-import-radio-copy {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.st-import-radio-title {
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.4;
}
.st-import-radio-desc {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.st-import-default-option {
  flex-direction: row;
  align-items: flex-start;
  gap: 8px;
  cursor: pointer;
}
.st-import-default-option input {
  flex: none;
  width: 15px;
  height: 15px;
  margin-top: 2px;
  accent-color: var(--st-brand);
}
.st-import-default-option strong {
  display: block;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.4;
}
.st-import-default-option small {
  display: block;
  margin-top: 2px;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.st-import-capacity {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}
.st-import-capacity.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 35%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 55%, var(--st-bg));
}
.st-import-capacity-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}
.st-import-capacity-label {
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
}
.st-import-capacity-value {
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 12px;
  font-weight: 700;
  line-height: 1.4;
}
.st-import-capacity.is-error .st-import-capacity-value {
  color: var(--st-danger);
}
.st-import-capacity p {
  margin: 0;
  font-size: 11px;
  line-height: 1.45;
}
.st-import-destination {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 9px 12px 10px;
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 58%, var(--st-bg));
}
.st-import-destination-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.st-import-destination-label {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
  white-space: nowrap;
}
.st-import-destination-row .st-el-select {
  flex: 1 1 200px;
  min-width: 0;
}
.st-import-destination-row .el-input {
  flex: 1 1 150px;
  min-width: 0;
}
.st-import-destination-hint {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}
.st-import-destination-hint.is-error {
  color: var(--st-danger);
}
.st-import-pick {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-import-source-tabs {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
  padding: 4px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-import-source-tab {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  min-height: 56px;
  padding: 9px 12px;
  border: 1px solid transparent;
  border-radius: 9px;
  background: transparent;
  color: var(--st-ink-3);
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-import-source-tab:hover {
    color: var(--st-ink);
  }
}
.st-import-source-tab:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-import-source-tab.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-bg);
  color: var(--st-ink);
  box-shadow: var(--st-shadow-1);
}
.st-import-source-tab-icon {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-bg) 72%, var(--st-bg-soft));
  color: var(--st-ink-3);
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-import-source-tab.is-active .st-import-source-tab-icon {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-import-source-tab-copy {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.st-import-source-tab-copy strong {
  color: inherit;
  font-size: 12.5px;
  font-weight: 650;
  line-height: 1.35;
}
.st-import-source-tab-copy small {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}
.st-import-pick-panel {
  min-width: 0;
}
.st-transfer-drop {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 224px;
  padding: 26px 16px;
  border: 1.5px dashed var(--st-line-2);
  border-radius: 14px;
  background: var(--st-bg-soft);
  text-align: center;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-transfer-drop:hover {
    border-color: var(--st-brand-line);
    background-color: color-mix(in srgb, var(--st-brand-soft) 30%, var(--st-bg));
  }
}
.st-transfer-drop:focus-visible {
  outline: none;
  border-color: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.st-transfer-drop.is-dragging {
  border-color: var(--st-brand);
  background-color: var(--st-brand-soft);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.st-transfer-drop-icon {
  display: inline-grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border: 1px solid var(--st-brand-line);
  border-radius: 14px;
  background: var(--st-bg);
  color: var(--st-brand-text);
  box-shadow: var(--st-shadow-1);
}
.st-transfer-drop-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13.5px;
  font-weight: 650;
  line-height: 1.4;
}
.st-transfer-drop-desc {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}
.st-transfer-drop-action {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 34px;
  margin-top: 4px;
  padding: 0 14px;
  border: 1px solid var(--st-brand-line);
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-bg) 82%, var(--st-brand-soft));
  color: var(--st-brand-text);
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
}
.st-import-paste {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}
.st-import-paste .st-hint {
  margin: 0;
}
.st-import-textarea :deep(.el-textarea__inner) {
  min-height: 228px !important;
  border-radius: 12px;
  font-family: var(--st-font-mono);
  font-size: 12px;
  line-height: 1.55;
}
.st-import-url-input :deep(.el-input__wrapper) {
  min-height: 38px;
  border-radius: 10px;
  font-family: var(--st-font-mono);
  font-size: 12px;
}
.st-import-error {
  margin: 0;
  padding: 8px 10px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  border-radius: 9px;
  background: var(--st-danger-soft);
}
.st-transfer-foot-summary {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-right: auto;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.45;
  text-align: left;
}

/* ---------------- 批量导出弹窗 ---------------- */
.st-export-shell {
  gap: 12px;
}
.st-export-hero {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 11px;
  overflow: hidden;
  padding: 14px 16px 12px;
  border: 1px solid color-mix(in srgb, var(--st-brand-line) 55%, var(--st-line));
  border-radius: 14px;
  background: var(--st-bg-soft);
}
.st-export-hero-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
  min-width: 0;
}
.st-export-hero-icon {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--st-brand-line);
  border-radius: 13px;
  background: linear-gradient(145deg, var(--st-bg), color-mix(in srgb, var(--st-brand-soft) 70%, var(--st-bg)));
  color: var(--st-brand-text);
  box-shadow: var(--st-shadow-1);
}
.st-export-hero-copy {
  display: flex;
  flex: 1 1 280px;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.st-export-hero-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 8px;
}
.st-export-hero-eyebrow {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 650;
  letter-spacing: 0.02em;
  line-height: 1.35;
}
.st-export-state {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 21px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 650;
  line-height: 1;
  white-space: nowrap;
}
.st-export-state::before {
  content: "";
  width: 5px;
  height: 5px;
  border-radius: 999px;
  background: currentColor;
  opacity: 0.85;
}
.st-export-state.is-all {
  border-color: color-mix(in srgb, var(--st-ok) 28%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-export-state.is-partial {
  border-color: color-mix(in srgb, var(--st-warn) 30%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-export-state.is-none {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-export-metrics {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 14px;
  min-width: 0;
}
.st-export-metric {
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
}
.st-export-metric-label {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.3;
  white-space: nowrap;
}
.st-export-metric-value {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 20px;
  font-weight: 700;
  line-height: 1.1;
  letter-spacing: -0.02em;
}
.st-export-metric-value small {
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0;
}
.st-export-metric-sep {
  width: 1px;
  height: 22px;
  background: var(--st-line);
}
.st-export-hero-note {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.st-export-select-group {
  display: inline-flex;
  flex: none;
  align-items: center;
  align-self: center;
  padding: 3px;
  border: 1px solid var(--st-line);
  border-radius: 11px;
  background: color-mix(in srgb, var(--st-bg) 86%, var(--st-bg-soft));
  box-shadow: var(--st-shadow-1);
}
.st-export-select-btn.el-button.st-btn {
  height: 32px;
  min-height: 32px;
  padding: 0 11px;
  gap: 5px;
  border-color: transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 600;
}
.st-export-select-btn.el-button.st-btn:disabled {
  opacity: 0.45;
}
@media (hover: hover) and (pointer: fine) {
  .st-export-select-btn.el-button.st-btn:hover:not(:disabled) {
    border-color: transparent;
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
}
.st-export-select-divider {
  width: 1px;
  height: 18px;
  margin: 0 2px;
  background: var(--st-line);
}
.st-export-progress {
  position: relative;
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-ink-3) 12%, var(--st-bg));
}
.st-export-progress-fill {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: linear-gradient(90deg, var(--st-brand), color-mix(in srgb, var(--st-teal) 70%, var(--st-brand)));
  transition: width 220ms var(--st-ease);
}
@media (prefers-reduced-motion: reduce) {
  .st-export-progress-fill {
    transition: none;
  }
}
.st-export-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 4px 0 2px;
}
.st-export-empty-icon {
  display: inline-grid;
  place-items: center;
  width: 40px;
  height: 40px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-export-empty .st-transfer-empty {
  width: 100%;
}
.st-export-shell .st-export-toolbar {
  align-items: center;
  padding: 1px 2px 0;
}
.st-export-shell .st-export-toolbar-title {
  align-items: center;
  gap: 6px 8px;
}
.st-export-shell .st-export-toolbar-title > span:first-child {
  font-size: 13px;
  font-weight: 650;
}
.st-export-shell .st-export-toolbar-actions {
  gap: 6px;
}
.st-export-shell .st-export-toolbar-actions :deep(.st-btn) {
  height: 30px;
  min-height: 30px;
  padding: 0 10px;
  gap: 5px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 600;
}
@media (hover: hover) and (pointer: fine) {
  .st-export-shell .st-export-toolbar-actions :deep(.st-btn:hover:not(:disabled)) {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
}
.st-export-shell .st-export-scroll {
  gap: 8px;
  max-height: clamp(280px, 50dvh, 520px);
  padding-right: 4px;
}
.st-export-group {
  border-radius: 13px;
}
.st-export-group.is-selected {
  border-color: color-mix(in srgb, var(--st-brand-line) 60%, var(--st-line));
}
.st-export-group.is-expanded {
  border-color: color-mix(in srgb, var(--st-brand-line) 78%, var(--st-line));
  box-shadow: var(--st-shadow-1);
}
.st-export-group .st-export-group-head {
  gap: 10px;
  padding: 9px 12px 9px 14px;
  background: linear-gradient(180deg, color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg)) 0%, var(--st-bg) 100%);
}
.st-export-group.is-expanded .st-export-group-head {
  border-bottom-color: var(--st-line);
}
.st-export-group .st-export-group-head :deep(.el-checkbox) {
  height: 34px;
  --el-checkbox-border-radius: 3px;
}
.st-export-shell :deep(.el-checkbox__inner) {
  border-radius: 3px;
}
.st-export-group .st-export-group-toggle {
  gap: 11px;
  min-height: 44px;
}
.st-export-group-avatar {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 38px;
  height: 38px;
  border: 1px solid var(--st-line);
  border-radius: 11px;
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 700;
  line-height: 1;
  letter-spacing: -0.02em;
}
.st-export-group-avatar.tone-0 {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 78%, var(--st-bg));
  color: var(--st-brand-text);
}
.st-export-group-avatar.tone-1 {
  border-color: color-mix(in srgb, var(--st-teal) 30%, var(--st-line));
  background: color-mix(in srgb, var(--st-teal-soft) 80%, var(--st-bg));
  color: var(--st-teal);
}
.st-export-group-avatar.tone-2 {
  border-color: color-mix(in srgb, var(--st-violet) 30%, var(--st-line));
  background: color-mix(in srgb, var(--st-violet-soft) 80%, var(--st-bg));
  color: var(--st-violet);
}
.st-export-group-avatar.tone-3 {
  border-color: color-mix(in srgb, var(--st-warn) 30%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn-soft) 80%, var(--st-bg));
  color: var(--st-warn);
}
.st-export-group-avatar.tone-4 {
  border-color: color-mix(in srgb, var(--st-ok) 30%, var(--st-line));
  background: color-mix(in srgb, var(--st-ok-soft) 80%, var(--st-bg));
  color: var(--st-ok);
}
.st-export-group-copy {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.st-export-group-copy .st-transfer-card-name {
  flex: none;
  font-size: 13.5px;
  line-height: 1.35;
}
.st-export-group-sub {
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-export-group.is-selected .st-export-group-sub {
  color: var(--st-ink-2);
}
.st-export-group .st-export-group-count {
  min-width: 56px;
  height: 25px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 650;
}
.st-export-group .st-export-group-count.is-selected {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-export-group .st-export-group-count.is-partial {
  border-color: color-mix(in srgb, var(--st-warn) 30%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-export-expand {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border: 1px solid transparent;
  border-radius: 8px;
  color: var(--st-ink-3);
  transition:
    transform var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-export-expand svg {
  transition: transform 180ms var(--st-ease);
}
.st-export-expand.is-open {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-export-expand.is-open svg {
  transform: rotate(180deg);
}
@media (hover: hover) and (pointer: fine) {
  .st-export-group-toggle:hover .st-export-expand:not(.is-open) {
    border-color: var(--st-line);
    background: var(--st-bg);
    color: var(--st-ink-2);
  }
}
.st-export-items {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 5px 6px 6px;
  background: color-mix(in srgb, var(--st-bg-soft) 30%, var(--st-bg));
  list-style: none;
}
.st-export-item-row {
  min-width: 0;
}
.st-export-item {
  display: flex;
  width: 100%;
  align-items: center;
  gap: 8px;
  min-width: 0;
  min-height: 46px;
  padding: 7px 10px;
  border: 0;
  border-radius: 9px;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-export-item.is-selected {
  background: color-mix(in srgb, var(--st-brand-soft) 30%, var(--st-bg));
}
.st-export-item-main {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  transition: opacity 160ms var(--st-ease);
}
.st-export-item.is-selected .st-export-item-main {
  opacity: 1;
}
.st-export-item.is-unselected .st-export-item-main {
  opacity: 0.38;
}
.st-export-item-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  min-width: 0;
}
.st-export-item-label {
  min-width: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.35;
  overflow-wrap: anywhere;
}
.st-export-item-url {
  display: block;
  min-width: 0;
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-export-item:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}
@media (hover: hover) and (pointer: fine) {
  .st-export-item.is-selected:hover {
    background: color-mix(in srgb, var(--st-brand-soft) 52%, var(--st-bg));
  }
  .st-export-item.is-unselected:hover {
    background: color-mix(in srgb, var(--st-bg-soft) 62%, var(--st-bg));
  }
  .st-export-item.is-unselected:hover .st-export-item-main {
    opacity: 0.58;
  }
}
.st-export-foot-summary {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  margin-right: auto;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 550;
  line-height: 1.45;
}
.st-export-foot-icon {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 24px;
  height: 24px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}

@media (max-width: 1023px) {
  .st-public-section > .st-public-section-head {
    padding: 12px 14px;
  }
  .st-public-section > .st-public-section-body {
    padding: 12px 14px;
  }
  .st-brand-editor {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-brand-editor-preview,
  .st-brand-editor-controls {
    padding: 14px;
  }
  .st-rc-tag-remove {
    height: 36px;
    padding: 0 10px;
  }
}
@media (max-width: 920px) {
  .st-import-workspace {
    grid-template-columns: minmax(0, 1fr);
    height: auto;
  }
  .st-import-main .st-transfer-scroll {
    max-height: clamp(280px, 44dvh, 420px);
  }
  .st-import-side {
    overflow: visible;
    padding-right: 0;
  }
}
@media (max-width: 900px) {
  .st-rc-layout {
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    height: auto;
  }
  .st-rc-groups {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-content: start;
    align-items: start;
    gap: 4px;
    height: auto;
    max-height: none;
    padding: 6px;
  }
  .st-rc-layout > .st-rc-groups[data-scroll-axis="y"] {
    overflow: visible;
    scrollbar-gutter: auto;
  }
  .st-rc-group-btn {
    min-height: 38px;
    padding: 6px 9px;
    align-items: flex-start;
  }
  .st-rc-panel {
    height: auto;
    max-height: clamp(440px, 60dvh, 640px);
  }
  .st-rc-panel-actions {
    justify-content: flex-start;
  }
  .st-rc-panel-actions > .el-button.st-btn--primary {
    margin-left: auto;
  }
  .st-rc-default-banner {
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
  }
  .st-rc-default-banner .st-pill {
    flex: 0 1 auto;
    max-width: 100%;
    height: auto;
    min-height: 21px;
    padding-top: 1px;
    padding-bottom: 1px;
    overflow: visible;
  }
  .st-rc-default-banner :deep(.el-tag__content) {
    overflow: visible;
    text-overflow: clip;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .st-rc-default-label {
    flex: 1 1 100%;
    overflow: visible;
    padding-left: 20px;
    font-size: 12px;
    line-height: 1.45;
    text-overflow: clip;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .st-rc-group-btn__meta {
    margin-top: 1px;
  }
  .st-rc-group-btn__name {
    overflow: visible;
    text-overflow: clip;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .st-rc-item-title {
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 5px 6px;
    overflow: visible;
  }
  .st-rc-item-name {
    flex: 1 1 100%;
    overflow: visible;
    font-size: 13px;
    line-height: 1.45;
    text-overflow: clip;
    white-space: normal;
    overflow-wrap: anywhere;
  }
}
@media (max-width: 639px) {
  .st-public-section > .st-public-section-head {
    gap: 10px;
    padding: 12px;
  }
  .st-public-section > .st-public-section-body {
    padding: 12px;
  }
  .st-public-section-heading p {
    font-size: 11.5px;
  }
  .st-more-settings-head {
    row-gap: 8px;
    padding: 12px;
  }
  .st-more-settings-toggle.el-button.st-btn {
    min-height: 36px;
  }
  .st-more-settings-body {
    gap: 10px;
    padding: 8px;
  }
  .st-more-block {
    padding: 12px;
    border-radius: 10px;
  }
  .st-more-block-head h4 {
    font-size: 14px;
  }
  .st-more-block-body {
    margin-top: 10px;
  }
  .st-more-switches {
    grid-template-columns: 1fr;
    gap: 8px;
  }
  .st-service-card {
    padding: 12px;
  }
  .st-inline-switch-row {
    gap: 12px;
    padding: 10px 12px;
  }
  .st-brand-editor {
    gap: 10px;
  }
  .st-brand-editor-preview,
  .st-brand-editor-controls {
    padding: 12px;
    border-radius: 10px;
  }
  .st-brand-editor-preview {
    gap: 10px;
  }
  .st-rc-panel {
    max-height: clamp(460px, 68dvh, 660px);
  }
  .st-remote-toolbar {
    width: 100%;
    gap: 6px;
  }
  .st-remote-search {
    flex: 1 1 100%;
    width: 100%;
    min-width: 0;
  }
  .st-remote-toolbar :deep(.st-btn) {
    min-height: 36px;
  }
  .st-rc-body {
    gap: 8px;
  }
  .st-rc-issue-banner {
    gap: 8px;
    padding: 10px;
  }
  .st-rc-issue-banner-icon {
    width: 28px;
    height: 28px;
    border-radius: 8px;
  }
  .st-rc-issue-banner-action.el-button.st-btn {
    min-height: 36px;
  }
  .st-rc-issue-banner-copy {
    flex-basis: 200px;
  }
  .st-rc-item-issue {
    padding: 5px 7px;
    font-size: 11.5px;
  }
  .st-rc-item-issue-text {
    flex-basis: 180px;
  }
  .st-transfer-shell {
    gap: 10px;
  }
  .st-transfer-shell :deep(.st-btn) {
    min-height: 36px;
  }
  .st-transfer-dialog-icon {
    width: 32px;
    height: 32px;
  }
  .st-transfer-summary {
    gap: 8px 10px;
    padding: 10px 12px;
  }
  .st-transfer-summary-main {
    flex-basis: 100%;
    gap: 8px 12px;
  }
  .st-transfer-summary-note {
    flex: 1 1 100%;
  }
  .st-transfer-stat-value {
    font-size: 17px;
  }
  .st-transfer-listbar {
    padding: 0;
  }
  .st-transfer-listbar-actions :deep(.st-btn) {
    height: auto;
    min-height: 34px;
    padding: 0 8px;
    font-size: 12px;
  }
  .st-transfer-card-head {
    padding: 6px 8px 6px 10px;
  }
  .st-transfer-card-head :deep(.el-checkbox),
  .st-transfer-item > :deep(.el-checkbox) {
    display: inline-flex;
    align-items: center;
    height: 36px;
    min-width: 32px;
  }
  .st-transfer-card-toggle {
    min-height: 40px;
  }
  .st-transfer-folder {
    width: 26px;
    height: 26px;
  }
  .st-transfer-item {
    padding: 10px;
  }
  .st-transfer-item-label {
    font-size: 13px;
  }
  .st-transfer-shell--export .st-transfer-scroll {
    max-height: clamp(260px, 44dvh, 440px);
  }
  .st-export-hero {
    gap: 9px;
    padding: 12px;
    border-radius: 12px;
  }
  .st-export-hero-main {
    gap: 10px;
  }
  .st-export-hero-icon {
    width: 38px;
    height: 38px;
    border-radius: 11px;
  }
  .st-export-hero-copy {
    flex-basis: calc(100% - 48px);
  }
  .st-export-metric-value {
    font-size: 18px;
  }
  .st-export-select-group {
    width: 100%;
    align-self: stretch;
  }
  .st-export-select-group .st-export-select-btn.el-button.st-btn {
    flex: 1 1 0;
    height: 38px;
    min-height: 38px;
    justify-content: center;
  }
  .st-export-shell .st-export-toolbar {
    align-items: flex-start;
  }
  .st-export-shell .st-export-toolbar-actions :deep(.st-btn) {
    height: 36px;
    min-height: 36px;
    padding: 0 10px;
  }
  .st-export-group .st-export-group-head {
    gap: 8px;
    padding: 7px 8px 7px 10px;
  }
  .st-export-group .st-export-group-toggle {
    gap: 9px;
    min-height: 42px;
  }
  .st-export-group-avatar {
    width: 34px;
    height: 34px;
    border-radius: 10px;
    font-size: 13px;
  }
  .st-export-group-copy .st-transfer-card-name {
    font-size: 13px;
  }
  .st-export-group .st-export-group-count {
    min-width: 48px;
    height: 24px;
    padding: 0 8px;
  }
  .st-export-expand {
    width: 26px;
    height: 26px;
  }
  .st-export-items {
    gap: 2px;
    padding: 4px 5px 5px;
  }
  .st-export-item {
    min-height: 48px;
    padding: 7px 9px;
  }
  .st-export-item-label {
    font-size: 13px;
  }
  .st-export-item-url {
    font-size: 10.5px;
  }
  .st-import-source-tabs {
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .st-import-source-tab {
    min-height: 52px;
    padding: 8px 10px;
  }
  .st-transfer-drop {
    min-height: 210px;
    padding: 20px 12px;
  }
  .st-import-textarea :deep(.el-textarea__inner) {
    min-height: 200px !important;
  }
  .st-import-summary {
    padding: 10px 12px;
  }
  .st-import-summary-title {
    font-size: 13.5px;
  }
  .st-import-stats {
    gap: 5px;
  }
  .st-import-stat {
    height: 26px;
    padding: 0 8px;
  }
  .st-import-workspace {
    gap: 10px;
  }
  .st-import-destination {
    padding: 8px 10px 10px;
  }
  .st-import-destination-label {
    width: 100%;
  }
  .st-import-destination-row .st-el-select,
  .st-import-destination-row .el-input {
    flex-basis: 100%;
  }
  .st-import-radio {
    padding: 9px 10px;
  }
  .st-import-radio input,
  .st-import-default-option input {
    width: 17px;
    height: 17px;
  }
  .st-transfer-foot-summary {
    display: none;
  }
  .st-rc-group-btn {
    min-height: 40px;
  }
  .st-rc-drag-handle {
    width: 28px;
    height: 28px;
  }
  .st-rc-drag-handle--group {
    width: 24px;
    height: 24px;
  }
  .st-rc-panel-head {
    gap: 8px 10px;
    padding: 10px 12px;
  }
  .st-rc-panel-actions {
    width: 100%;
    gap: 4px;
    justify-content: flex-start;
  }
  .st-rc-panel-actions .st-rc-compact-btn.st-btn--sm {
    padding: 0 8px;
  }
  .st-rc-panel-actions .st-rc-compact-btn.st-btn--sm:active:not(:disabled),
  .st-rc-item-actions .el-button.st-btn:active:not(:disabled) {
    background: var(--st-bg-soft);
  }
  .st-rc-item {
    align-items: flex-start;
    gap: 6px;
    padding: 12px 10px;
  }
  .st-rc-item-head {
    flex: 1 1 100%;
  }
  .st-rc-item-main {
    flex: 1 1 0%;
  }
  .st-rc-item-name {
    font-size: 13.5px;
  }
  .st-rc-item .st-pill {
    height: 21px;
    padding: 0 7px;
    font-size: 11px;
  }
  .st-rc-item-url {
    margin-top: 4px;
  }
  .st-rc-item-actions {
    width: 100%;
    gap: 2px;
    justify-content: flex-start;
  }
  .st-rc-item-actions .st-el-icon-btn {
    width: 36px;
    height: 36px;
    border-color: transparent;
    background: transparent;
  }
  .st-rc-item-actions .el-button.st-btn.st-btn--sm {
    height: 36px;
    width: auto;
    padding: 0 6px;
    gap: 3px;
    border-color: transparent;
    background: transparent;
    font-size: 12px;
  }
  .st-tag-palette-meta {
    font-size: 13px;
  }
  .st-rc-tag {
    height: 22px;
    padding: 0 8px;
    font-size: 11.5px;
  }
  .st-rc-tag-remove {
    height: 40px;
    padding: 0 10px;
  }
}
@media (max-width: 380px) {
  .st-rc-item-actions .st-el-icon-btn {
    width: 34px;
    height: 34px;
  }
  .st-rc-item-actions .el-button.st-btn.st-btn--sm {
    padding: 0 5px;
    gap: 2px;
  }
}
@media (max-width: 340px) {
  .st-rc-default-label {
    padding-left: 0;
    font-size: 11.5px;
  }
  .st-rc-item-actions {
    gap: 1px;
  }
  .st-rc-item-actions .el-button.st-btn.st-btn--sm {
    padding: 0 3px;
  }
}

@media (max-width: 639px) {
  .st-rc-editor :deep(.el-input__wrapper),
  .st-rc-editor :deep(.el-select__wrapper) {
    min-height: 40px;
    border-radius: 10px;
  }
  .st-rc-editor :deep(.el-input__inner) {
    height: 38px;
    font-size: 16px;
  }
  .st-rc-editor :deep(.el-select__selected-item),
  .st-rc-editor :deep(.el-select__placeholder) {
    font-size: 15px;
  }
  .st-rc-tag-editor {
    padding: 12px;
  }
  .st-rc-tag-add.el-button.st-btn {
    height: 40px;
    border-radius: 10px;
  }
  .st-rc-tag-remove {
    height: 40px;
    padding: 0 10px;
    border-radius: 10px;
  }
}
.st-dyn-picker-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.st-dyn-picker-item {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  transition:
    border-color var(--st-t-fast, 0.16s) var(--st-ease, ease),
    background var(--st-t-fast, 0.16s) var(--st-ease, ease);
}
.st-dyn-picker-item.is-selected {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}
.st-dyn-picker-item.is-existing {
  opacity: 0.62;
}
.st-dyn-picker-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  width: 100%;
  padding: 10px 12px;
  border: 0;
  border-radius: 10px;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
}
.st-dyn-picker-row:disabled {
  cursor: default;
}
.st-dyn-picker-row:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}
.st-dyn-picker-check {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  margin-top: 1px;
  border: 1.5px solid var(--st-line-2);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-brand-ink);
}
.st-dyn-picker-item.is-selected .st-dyn-picker-check,
.st-dyn-picker-item.is-existing .st-dyn-picker-check {
  border-color: var(--st-brand);
  background: var(--st-brand);
}
.st-dyn-picker-copy {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.st-dyn-picker-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  color: var(--st-ink);
  font-size: 13px;
}
.st-dyn-picker-desc {
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.5;
  word-break: break-word;
}
</style>
