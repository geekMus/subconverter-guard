<script setup lang="ts">
import type { RemoteConfigItem, RuntimeSettings } from "@shared/types";
import type { UploadFile } from "element-plus";
import {
  ArrowDown,
  ArrowUp,
  Camera,
  FolderPlus,
  Globe,
  Link2,
  Palette,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Star,
  Tag,
  Trash2,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { applyBranding } from "../branding";
import { useDraft } from "../composables/useDraft";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import BrandMark from "./ui/BrandMark.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  version?: string;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
}>();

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

async function focusFirstError() {
  await nextTick();
  const formEl = document.getElementById("public-page-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const focusable = target.matches("input, textarea, button")
    ? target
    : target.querySelector<HTMLElement>("input:not([type='hidden']), textarea, button");
  focusable?.focus({ preventScroll: true });
}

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
    emit("notify", "图标已更新，保存配置后生效", "ok");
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
  emit("notify", "已恢复默认图标，保存配置后生效", "ok");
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
        entry.item.label.toLowerCase().includes(query) || entry.item.url.toLowerCase().includes(query),
    );
    if (entries.length > 0) result.push({ ...group, entries, matched: entries.length });
  }
  return result;
});

const activeGroup = computed(
  () => visibleGroups.value.find((group) => group.name === activeGroupName.value) ?? visibleGroups.value[0] ?? null,
);
const activeGroupIndex = computed(() => {
  const name = activeGroup.value?.name;
  return name ? allGroups.value.findIndex((group) => group.name === name) : -1;
});
const defaultItem = computed(() => form.remoteConfigs[0] ?? null);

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
  return form.remoteConfigs[0]?.group === name;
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

function itemPosition(entry: RemoteConfigEntry): { index: number; total: number } {
  const group = allGroups.value.find((item) => item.name === entry.item.group);
  if (!group) return { index: 0, total: 1 };
  const index = group.entries.findIndex((item) => item.index === entry.index);
  return { index: index < 0 ? 0 : index, total: group.entries.length };
}

function canMoveGroup(direction: -1 | 1): boolean {
  if (searchQuery.value) return false;
  const index = activeGroupIndex.value;
  return direction < 0 ? index > 0 : index >= 0 && index < allGroups.value.length - 1;
}

function canMoveConfig(entry: RemoteConfigEntry, direction: -1 | 1): boolean {
  if (searchQuery.value) return false;
  const position = itemPosition(entry);
  return direction < 0 ? position.index > 0 : position.index < position.total - 1;
}

function moveGroup(name: string, direction: -1 | 1) {
  if (!canMoveGroup(direction)) return;
  const groups = groupedItems();
  const index = groups.findIndex((group) => group.name === name);
  const target = index + direction;
  if (index < 0 || target < 0 || target >= groups.length) return;
  const [moved] = groups.splice(index, 1);
  if (!moved) return;
  groups.splice(target, 0, moved);
  writeGroupedItems(groups);
  activeGroupName.value = name;
  emit("notify", `已调整分组「${name}」顺序，保存后生效`, "ok");
}

function moveConfig(entry: RemoteConfigEntry, direction: -1 | 1) {
  if (!canMoveConfig(entry, direction)) return;
  const groups = groupedItems();
  const group = groups.find((item) => item.name === entry.item.group);
  if (!group) return;
  const index = group.items.indexOf(entry.item);
  const target = index + direction;
  if (index < 0 || target < 0 || target >= group.items.length) return;
  const current = group.items[index];
  const other = group.items[target];
  if (!current || !other) return;
  group.items[index] = other;
  group.items[target] = current;
  writeGroupedItems(groups);
  emit("notify", "已调整配置顺序，保存后生效", "ok");
}

function setDefaultConfig(entry: RemoteConfigEntry) {
  if (entry.index === 0) return;
  const target = form.remoteConfigs[entry.index];
  if (!target) return;
  const groups = groupedItems();
  const groupIndex = groups.findIndex((group) => group.items.includes(target));
  if (groupIndex < 0) return;
  const [group] = groups.splice(groupIndex, 1);
  if (!group) return;
  group.items = [target, ...group.items.filter((item) => item !== target)];
  groups.unshift(group);
  writeGroupedItems(groups);
  activeGroupName.value = target.group;
  emit("notify", `已将「${target.label}」设为公开页默认配置，保存后生效`, "ok");
}

function validateGroupName(raw: string): string {
  const group = raw.trim();
  if (!group) return "分组不能为空";
  if ([...group].length > 40) return "分组最多 40 个字符";
  if (/[\u0000-\u001f\u007f]/.test(group)) return "分组不能包含控制字符";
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
  if (!label) return "名称不能为空";
  if ([...label].length > 120) return "名称最多 120 个字符";
  if (/[\u0000-\u001f\u007f]/.test(label)) return "名称不能包含控制字符";
  if (!url) return "配置地址不能为空";
  if (url.length > 1024) return "配置地址最多 1024 个字符";
  if (/\s/.test(url)) return "配置地址不能包含空白字符";
  if (!isValidHttpUrl(url)) return "配置地址需为有效的 http(s) URL";
  return "";
}

const configDialogOpen = ref(false);
const configDialogMode = ref<"create" | "edit" | "group">("create");
const editingConfigIndex = ref<number | null>(null);
const configForm = reactive({ group: "", label: "", url: "" });
const configFormError = ref("");
const groupNameOptions = computed(() => allGroups.value.map((group) => group.name));
const configDialogTitle = computed(() => {
  if (configDialogMode.value === "group") return "新增分组";
  if (configDialogMode.value === "edit") return "编辑远程配置";
  return "新增远程配置";
});
const configDialogDescription = computed(() => {
  if (configDialogMode.value === "group") return "创建新分组并添加第一条配置；保存配置后在公开转换页生效。";
  if (configDialogMode.value === "edit") return "可调整所属分组、显示名称和配置地址；保存配置后生效。";
  return "填写所属分组、显示名称和配置地址；保存配置后在公开转换页生效。";
});

function openConfigCreate() {
  configDialogMode.value = "create";
  editingConfigIndex.value = null;
  configForm.group = activeGroup.value?.name ?? allGroups.value[0]?.name ?? "";
  configForm.label = "";
  configForm.url = "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function openGroupCreate() {
  configDialogMode.value = "group";
  editingConfigIndex.value = null;
  configForm.group = "";
  configForm.label = "";
  configForm.url = "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function openConfigEdit(entry: RemoteConfigEntry) {
  configDialogMode.value = "edit";
  editingConfigIndex.value = entry.index;
  configForm.group = entry.item.group;
  configForm.label = entry.item.label;
  configForm.url = entry.item.url;
  configFormError.value = "";
  configDialogOpen.value = true;
}

function validateConfigForm(): string {
  const group = configForm.group.trim();
  const groupError = validateGroupName(group);
  if (groupError) return groupError;
  if (configDialogMode.value === "group" && allGroups.value.some((item) => item.name === group)) {
    return "该分组已存在，请直接在该分组内新增配置";
  }
  if (configDialogMode.value !== "edit" && form.remoteConfigs.length >= 300) {
    return "远程配置最多 300 项";
  }
  return remoteItemError({ group, label: configForm.label, url: configForm.url });
}

function submitConfigEditor() {
  const error = validateConfigForm();
  if (error) {
    configFormError.value = error;
    return;
  }
  const next: RemoteConfigItem = {
    group: configForm.group.trim(),
    label: configForm.label.trim(),
    url: configForm.url.trim(),
  };
  if (configDialogMode.value === "edit") {
    const index = editingConfigIndex.value;
    const removed = index === null ? null : (form.remoteConfigs[index] ?? null);
    if (removed) {
      const groups = groupedItems();
      for (const group of groups) group.items = group.items.filter((item) => item !== removed);
      const targetGroup = groups.find((group) => group.name === next.group);
      if (targetGroup) targetGroup.items.push(next);
      else groups.push({ name: next.group, items: [next] });
      writeGroupedItems(groups);
      activeGroupName.value = next.group;
      emit("notify", `已更新远程配置「${next.label}」，保存配置后生效`, "ok");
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
        ? `已新增分组「${next.group}」，保存配置后生效`
        : `已添加远程配置「${next.label}」，保存配置后生效`,
      "ok",
    );
  }
  configDialogOpen.value = false;
  configFormError.value = "";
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
    renameFormError.value = "分组名称已存在，请使用其他名称";
    return;
  }
  if (nextName !== original) {
    form.remoteConfigs = form.remoteConfigs.map((item) =>
      item.group === original ? { ...item, group: nextName } : { ...item },
    );
    activeGroupName.value = nextName;
    emit("notify", `已将分组「${original}」重命名为「${nextName}」，保存配置后生效`, "ok");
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
        ? "当前默认项位于该分组，删除后将自动使用剩余第一项作为默认。"
        : "";
    return `确认删除分组「${target.name}」及其中的 ${target.count} 条配置吗？保存配置后公开转换页将不再显示该分组。${extra}`;
  }
  return `确认删除远程配置「${target.label}」吗？保存配置后该选项将从公开转换页移除。`;
});

function requestDeleteConfig(entry: RemoteConfigEntry) {
  pendingDelete.value = { kind: "item", index: entry.index, label: entry.item.label };
}

function requestDeleteGroup(name: string) {
  const group = allGroups.value.find((item) => item.name === name);
  if (!group) return;
  pendingDelete.value = {
    kind: "group",
    name,
    count: group.total,
    hasDefault: form.remoteConfigs[0]?.group === name,
  };
}

function confirmDelete() {
  const target = pendingDelete.value;
  if (!target) return;
  pendingDelete.value = null;
  if (target.kind === "group") {
    form.remoteConfigs = form.remoteConfigs
      .filter((item) => item.group !== target.name)
      .map((item) => ({ ...item }));
    emit("notify", `已删除分组「${target.name}」，保存配置后生效`, "ok");
  } else {
    form.remoteConfigs = form.remoteConfigs
      .filter((_, index) => index !== target.index)
      .map((item) => ({ ...item }));
    emit("notify", "已删除远程配置，保存配置后生效", "ok");
  }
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
    const settings = await api.getSettings();
    commitSettings(settings);
    applyBranding(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    loadError.value = message;
    emit("notify", `加载公开页配置失败：${message}`, "err");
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
  if ([...f.brandName.trim()].length > 32) errors.brandName = "站点名称最多 32 个字符";
  if (f.brandIcon && f.brandIcon.length > 300000) errors.brandIcon = "站点图标数据过大，请压缩后再上传";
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
  if (f.remoteConfigs.length > 300) {
    errors.remoteConfigs = "远程配置最多 300 项";
  } else {
    for (let index = 0; index < f.remoteConfigs.length; index += 1) {
      const item = f.remoteConfigs[index];
      if (!item) continue;
      const itemError = remoteItemError(item);
      if (itemError) {
        errors.remoteConfigs = `远程配置第 ${index + 1} 项：${itemError}`;
        break;
      }
    }
  }
  return errors;
}

function settingsPayload(): RuntimeSettings {
  const f = form;
  const d = DEFAULT_SETTINGS;
  return {
    ...f,
    brandName: f.brandName.trim(),
    brandIcon: f.brandIcon,
    versionProvider: f.versionProvider.trim(),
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
    emit("notify", "公开页配置已保存并立即生效", "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : "未知错误";
    const field = /远程配置/.test(message)
      ? "remoteConfigs"
      : /公开访问地址/.test(message)
        ? "shortLinkPublicBaseUrl"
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
      await focusFirstError();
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
  renameDialogOpen.value = false;
  pendingDelete.value = null;
  emit("notify", "已放弃未保存的更改", "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page st-public-page">
    <DraftSaveBar
      v-if="settingsDirty"
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      hint="保存后立即生效 · 可按 Ctrl/⌘ + S 快速保存"
      compact-hint="保存后立即生效"
      save-label="保存配置"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loadingSettings && !loaded" label="正在加载公开页配置..." />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">加载公开页配置失败：{{ loadError }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        重新加载
      </UiButton>
    </div>

    <template v-else>
      <form id="public-page-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="`保存公开页配置失败：${saveError}`"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="public-brand" class="st-card st-settings-section lg:col-span-2">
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
                  <p v-else class="st-hint">显示在公开转换页、后台侧栏、登录页与浏览器标题，留空使用 Subgate。</p>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section id="public-remote-configs" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head st-remote-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Globe class="h-3.5 w-3.5" /></span>
              <h3>远程配置</h3>
              <el-tag class="st-pill st-pill--compact">{{ allGroups.length }} 组 · {{ form.remoteConfigs.length }} 项</el-tag>
            </div>
            <div class="st-remote-toolbar">
              <el-input
                v-model="remoteConfigSearch"
                class="st-remote-search"
                placeholder="搜索分组、名称或地址"
                aria-label="搜索远程配置"
                clearable
                :prefix-icon="Search"
                @keydown.enter.prevent
              />
              <UiButton type="button" variant="quiet" size="sm" @click="openGroupCreate">
                <FolderPlus class="h-3.5 w-3.5" />
                新增分组
              </UiButton>
            </div>
          </header>
          <div class="st-settings-section-body st-rc-body">
            <p class="st-hint !mt-0">
              公开转换页「远程配置」下拉选项按分组展示，首项作为默认选中项；修改后保存配置生效。
            </p>
            <p v-if="fieldErrors.remoteConfigs" class="st-field-error" role="alert">
              {{ fieldErrors.remoteConfigs }}
            </p>
            <div v-if="defaultItem" class="st-rc-default-banner">
              <Star class="h-3.5 w-3.5" aria-hidden="true" />
              <span>默认选中</span>
              <el-tag class="st-pill st-pill--compact">{{ defaultItem.group }}</el-tag>
              <span class="st-rc-default-label">{{ defaultItem.label }}</span>
            </div>

            <div v-if="allGroups.length" class="st-rc-layout">
              <UiScrollArea as="nav" class="st-rc-groups" axis="y" aria-label="远程配置分组">
                <template v-if="visibleGroups.length">
                  <el-button
                    v-for="group in visibleGroups"
                    :key="group.name"
                    class="st-rc-group-btn"
                    :class="{ 'is-active': activeGroup?.name === group.name }"
                    :aria-current="activeGroup?.name === group.name ? 'true' : undefined"
                    :title="group.name"
                    @click="activeGroupName = group.name"
                  >
                    <span class="st-rc-group-btn__name">{{ group.name }}</span>
                    <span class="st-rc-group-btn__meta">
                      <Star
                        v-if="isDefaultGroup(group.name)"
                        class="st-rc-default-star"
                        aria-label="包含默认项"
                      />
                      <span class="st-rc-count">
                        {{ group.matched < group.total ? `${group.matched}/${group.total}` : group.total }}
                      </span>
                    </span>
                  </el-button>
                </template>
                <p v-else class="st-rc-groups-empty">没有匹配的分组</p>
              </UiScrollArea>

              <section v-if="activeGroup" class="st-rc-panel" :aria-label="`分组 ${activeGroup.name}`">
                <header class="st-rc-panel-head">
                  <div class="st-rc-panel-title">
                    <h4>{{ activeGroup.name }}</h4>
                    <p>
                      {{
                        activeGroup.matched < activeGroup.total
                          ? `匹配 ${activeGroup.matched} / 共 ${activeGroup.total} 项`
                          : `${activeGroup.total} 项配置`
                      }}
                    </p>
                  </div>
                  <div class="st-rc-panel-actions">
                    <div class="st-rc-move-group" role="group" aria-label="调整分组顺序">
                      <el-button
                        class="st-el-icon-btn"
                        :disabled="!canMoveGroup(-1)"
                        title="上移分组"
                        aria-label="上移分组"
                        @click="moveGroup(activeGroup.name, -1)"
                      >
                        <ArrowUp class="h-3.5 w-3.5" />
                      </el-button>
                      <el-button
                        class="st-el-icon-btn"
                        :disabled="!canMoveGroup(1)"
                        title="下移分组"
                        aria-label="下移分组"
                        @click="moveGroup(activeGroup.name, 1)"
                      >
                        <ArrowDown class="h-3.5 w-3.5" />
                      </el-button>
                    </div>
                    <UiButton type="button" variant="quiet" size="sm" @click="openRenameGroup(activeGroup.name)">
                      <Pencil class="h-3.5 w-3.5" />
                      重命名
                    </UiButton>
                    <UiButton
                      type="button"
                      variant="danger-quiet"
                      size="sm"
                      @click="requestDeleteGroup(activeGroup.name)"
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                      删除分组
                    </UiButton>
                    <UiButton type="button" variant="primary" size="sm" @click="openConfigCreate">
                      <Plus class="h-3.5 w-3.5" />
                      新增配置
                    </UiButton>
                  </div>
                </header>

                <UiScrollArea v-if="activeGroup.entries.length" :key="activeGroup.name" as="ul" class="st-rc-items" axis="y">
                  <li
                    v-for="entry in activeGroup.entries"
                    :key="entry.index"
                    class="st-rc-item"
                    :class="{ 'is-default': entry.index === 0 }"
                  >
                    <div class="st-rc-item-main">
                      <div class="st-rc-item-title">
                        <span class="st-rc-item-name">{{ entry.item.label }}</span>
                        <el-tag
                          v-if="entry.index === 0"
                          class="st-pill st-pill--compact st-rc-default-tag"
                        >
                          默认
                        </el-tag>
                      </div>
                      <p class="st-rc-item-url mono" :title="entry.item.url">{{ entry.item.url }}</p>
                    </div>
                    <div class="st-rc-item-actions">
                      <div class="st-rc-move-item" role="group" aria-label="调整配置顺序">
                        <el-button
                          class="st-el-icon-btn"
                          :disabled="!canMoveConfig(entry, -1)"
                          title="上移配置"
                          aria-label="上移配置"
                          @click="moveConfig(entry, -1)"
                        >
                          <ArrowUp class="h-3.5 w-3.5" />
                        </el-button>
                        <el-button
                          class="st-el-icon-btn"
                          :disabled="!canMoveConfig(entry, 1)"
                          title="下移配置"
                          aria-label="下移配置"
                          @click="moveConfig(entry, 1)"
                        >
                          <ArrowDown class="h-3.5 w-3.5" />
                        </el-button>
                      </div>
                      <UiButton
                        v-if="entry.index !== 0"
                        type="button"
                        variant="quiet"
                        size="sm"
                        :disabled="Boolean(searchQuery)"
                        @click="setDefaultConfig(entry)"
                      >
                        <Star class="h-3.5 w-3.5" />
                        设为默认
                      </UiButton>
                      <UiButton type="button" variant="quiet" size="sm" @click="openConfigEdit(entry)">
                        <Pencil class="h-3.5 w-3.5" />
                        编辑
                      </UiButton>
                      <UiButton type="button" variant="danger-quiet" size="sm" @click="requestDeleteConfig(entry)">
                        <Trash2 class="h-3.5 w-3.5" />
                        删除
                      </UiButton>
                    </div>
                  </li>
                </UiScrollArea>
                <div v-else class="st-rc-panel-empty">
                  <p>{{ searchQuery ? "当前分组没有匹配的配置" : "该分组暂无配置" }}</p>
                  <UiButton v-if="!searchQuery" type="button" variant="quiet" size="sm" @click="openConfigCreate">
                    <Plus class="h-3.5 w-3.5" />
                    新增配置
                  </UiButton>
                </div>
              </section>

              <div v-else class="st-rc-empty">
                <span class="st-rc-empty-icon" aria-hidden="true"><Search class="h-5 w-5" /></span>
                <p class="st-rc-empty-title">没有匹配的远程配置</p>
                <p class="st-rc-empty-desc">换一个关键词，或清空搜索查看全部分组。</p>
                <UiButton type="button" variant="quiet" size="sm" @click="remoteConfigSearch = ''">
                  清空搜索
                </UiButton>
              </div>
            </div>

            <div v-else class="st-rc-empty st-rc-empty--global">
              <span class="st-rc-empty-icon" aria-hidden="true"><Globe class="h-5 w-5" /></span>
              <p class="st-rc-empty-title">暂无远程配置分组</p>
              <p class="st-rc-empty-desc">
                新增分组并添加第一条配置后，会出现在公开转换页的远程配置下拉列表中。
              </p>
              <UiButton type="button" variant="primary" size="sm" @click="openGroupCreate">
                <FolderPlus class="h-3.5 w-3.5" />
                新增分组
              </UiButton>
            </div>
          </div>
        </section>

        <section id="public-shortlink" class="st-card st-settings-section lg:col-span-2">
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

        <section id="public-version" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--cyan"><Tag class="h-3.5 w-3.5" /></span>
              <h3>页脚与版本标识</h3>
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
                <p class="st-hint">留空则不显示提供者；保存后同步公开页页脚版权信息与 /version 返回。</p>
              </div>
              <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                <p class="text-[11px] tracking-[0.06em] text-ink-3">当前 /version 返回</p>
                <code class="mono mt-1 block break-all text-[12px] text-ink">{{ versionPreview }}</code>
              </div>
            </div>
          </div>
        </section>
      </form>
    </template>

    <UiDialog
      :open="configDialogOpen"
      size="sm"
      :title="configDialogTitle"
      :description="configDialogDescription"
      @update:open="(value) => !value && (configDialogOpen = false)"
    >
      <form id="remote-config-editor" class="space-y-3" @submit.prevent="submitConfigEditor">
        <div>
          <label class="st-label st-label--required" for="remote-config-group">
            {{ configDialogMode === "group" ? "分组名称" : "分组" }}
          </label>
          <el-input
            v-if="configDialogMode === 'group'"
            id="remote-config-group"
            v-model="configForm.group"
            maxlength="40"
            placeholder="例如 我的规则"
            autocomplete="off"
          />
          <el-select
            v-else
            id="remote-config-group"
            v-model="configForm.group"
            class="w-full"
            filterable
            allow-create
            default-first-option
            aria-label="分组"
            placeholder="选择或输入新分组名称"
          >
            <el-option v-for="name in groupNameOptions" :key="name" :label="name" :value="name" />
          </el-select>
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-label">名称</label>
          <el-input
            id="remote-config-label"
            v-model="configForm.label"
            maxlength="120"
            placeholder="例如 CM_Online 默认版"
            autocomplete="off"
          />
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-url">配置地址</label>
          <el-input
            id="remote-config-url"
            v-model="configForm.url"
            maxlength="1024"
            placeholder="https://example.com/config.ini"
            autocomplete="off"
            spellcheck="false"
          />
        </div>
        <p v-if="configFormError" class="st-field-error" role="alert">{{ configFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="configDialogOpen = false">取消</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitConfigEditor">
          {{
            configDialogMode === "edit"
              ? "保存修改"
              : configDialogMode === "group"
                ? "创建分组"
                : "添加配置"
          }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="renameDialogOpen"
      size="sm"
      title="重命名分组"
      description="重命名后该分组下的全部配置会同步更新；保存配置后生效。"
      @update:open="(value) => !value && (renameDialogOpen = false)"
    >
      <form id="remote-group-rename-form" class="space-y-3" @submit.prevent="submitRenameGroup">
        <div>
          <label class="st-label st-label--required" for="remote-group-rename">分组名称</label>
          <el-input
            id="remote-group-rename"
            v-model="renameForm.name"
            maxlength="40"
            placeholder="输入新的分组名称"
            autocomplete="off"
          />
        </div>
        <p v-if="renameFormError" class="st-field-error" role="alert">{{ renameFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="renameDialogOpen = false">取消</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitRenameGroup">保存名称</UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="pendingDelete?.kind === 'group' ? '删除分组' : '删除远程配置'"
      :message="pendingDeleteMessage"
      :confirm-label="pendingDelete?.kind === 'group' ? '删除分组' : '删除配置'"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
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
.st-rc-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.st-rc-default-banner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.45;
}
.st-rc-default-banner > svg {
  flex: none;
  color: var(--st-brand-text);
}
.st-rc-default-label {
  min-width: 0;
  color: var(--st-ink);
  font-weight: 600;
  overflow-wrap: anywhere;
}
.st-rc-layout {
  display: grid;
  grid-template-columns: minmax(168px, 210px) minmax(0, 1fr);
  gap: 12px;
  align-items: stretch;
  min-width: 0;
  height: 504px;
}
.st-rc-groups {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  min-height: 0;
  height: 100%;
  padding: 6px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-rc-groups .st-rc-group-btn.el-button {
  display: flex;
  flex: none;
  width: 100%;
  height: auto;
  min-height: 36px;
  margin: 0;
  padding: 7px 9px;
  justify-content: flex-start;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  font-family: var(--st-font);
  font-size: 12px;
  font-weight: 500;
  line-height: 1.35;
  text-align: left;
  white-space: normal;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-rc-groups .st-rc-group-btn.el-button > span {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
  min-width: 0;
}
.st-rc-groups .st-rc-group-btn.el-button:hover {
  border-color: var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink);
}
.st-rc-groups .st-rc-group-btn.el-button.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}
.st-rc-groups .st-rc-group-btn.el-button:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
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
.st-rc-groups .st-rc-group-btn.is-active .st-rc-count {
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
  border-radius: 12px;
  background: var(--st-bg);
}
.st-rc-panel-head {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 62%, var(--st-bg));
}
.st-rc-panel-title {
  min-width: 0;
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
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}
.st-rc-panel-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 6px;
}
.st-rc-move-group,
.st-rc-move-item {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}
.st-rc-move-group .st-el-icon-btn + .st-el-icon-btn,
.st-rc-move-item .st-el-icon-btn + .st-el-icon-btn {
  margin-left: 0;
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
  gap: 8px 12px;
  padding: 10px 12px;
}
.st-rc-item + .st-rc-item {
  border-top: 1px solid var(--st-line);
}
.st-rc-item.is-default {
  background: color-mix(in srgb, var(--st-brand-soft) 48%, transparent);
}
.st-rc-item-main {
  flex: 1 1 240px;
  min-width: 0;
}
.st-rc-item-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.st-rc-item-name {
  min-width: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.st-rc-item-url {
  margin: 3px 0 0;
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-rc-item-actions {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
}
.st-rc-default-tag {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-rc-panel-empty {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 0;
  overflow-y: auto;
  padding: 28px 16px;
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

@media (max-width: 1023px) {
  .st-brand-editor {
    grid-template-columns: minmax(0, 1fr);
  }
}
@media (max-width: 900px) {
  .st-rc-layout {
    grid-template-columns: minmax(0, 1fr);
    height: auto;
  }
  .st-rc-groups {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-content: start;
    align-items: start;
    height: 188px;
  }
  .st-rc-panel {
    height: 420px;
  }
  .st-rc-panel-actions {
    justify-content: flex-start;
  }
}
@media (max-width: 639px) {
  .st-rc-panel {
    height: 400px;
  }
  .st-remote-toolbar {
    width: 100%;
  }
  .st-remote-search {
    flex: 1 1 150px;
    width: auto;
    min-width: 0;
  }
  .st-rc-panel-head {
    padding: 10px;
  }
  .st-rc-panel-actions {
    width: 100%;
    justify-content: flex-start;
  }
  .st-rc-item {
    padding: 10px;
  }
  .st-rc-item-actions {
    width: 100%;
    justify-content: flex-start;
    padding-top: 8px;
    border-top: 1px solid var(--st-line);
  }
  .st-rc-item-url {
    overflow: visible;
    overflow-wrap: anywhere;
    white-space: normal;
  }
}
</style>
