<script setup lang="ts">
import { acceptLanguage, locale, localeTag, t } from "@shared/i18n";
import {
  ArrowLeftRight,
  Check,
  ChevronDown,
  CircleAlert,
  CircleCheck,
  ClipboardPaste,
  Copy,
  ExternalLink,
  Info,
  Link2,
  Monitor,
  Moon,
  QrCode,
  RefreshCw,
  RotateCcw,
  ScanSearch,
  Scissors,
  Server,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Smartphone,
  Sun,
  TriangleAlert,
  X,
} from "lucide-vue-next";
import { ElMessage } from "element-plus/es/components/message/index";
import {
  computed,
  defineAsyncComponent,
  defineComponent,
  h,
  nextTick,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  watch,
} from "vue";
import type { ComponentPublicInstance } from "vue";
import { isCustomProtocolUrl, watchClientImportFallback } from "@shared/clientImport";
import { tagStyle } from "../shared/remoteConfig";
import type {
  AnnouncementLevel,
  PublicAnnouncement,
  RemoteConfigGroup,
  RemoteConfigTag,
  RuleInspection,
} from "../shared/types";
import defaultBrandIcon from "../web/assets/brand-mark.svg";
import { copyToClipboard } from "../web/clipboard";
import { POPUP_OFFSET } from "../web/popupOffset";
import { useCopyFeedback } from "../web/composables/useCopyFeedback";
import { installProjectAttribution } from "../web/project";
import { generateQrSvg } from "@shared/qrcode";
import LocaleToggle from "../web/components/ui/LocaleToggle.vue";
import TabPanelTransition from "../web/components/ui/TabPanelTransition.vue";
import { getRequestedThemePreference, setThemePreference, themePreference } from "../web/theme";
import PubHelp from "./PubHelp.vue";
import PubTextarea from "./PubTextarea.vue";
import {
  buildSubPath,
  createDefaultForm,
  parseSubPath,
  TARGET_OPTIONS,
  targetOptionGroups,
  validateConverterForm,
  type ConverterForm,
} from "./converter";

const RuleInspectSection = defineAsyncComponent({
  loader: () => import("./RuleInspectSection.vue"),
  loadingComponent: defineComponent({
    name: "PubRuleInspectLoading",
    render() {
      return h("div", { class: "pub-inspect-placeholder", role: "status" }, [
        h("span", { class: "pub-inspect-placeholder__dot", "aria-hidden": "true" }),
        h("span", t("正在加载规则检验...")),
      ]);
    },
  }),
  delay: 0,
});

const RuleInspectReportDialog = defineAsyncComponent(
  () => import("../web/components/rule-inspect/RuleInspectReportDialog.vue"),
);

interface PublicConfig {
  brandName: string;
  brandIcon: string;
  convertEnabled: boolean;
  shortLink: {
    enabled: boolean;
    serviceEnabled: boolean;
    disabledReason: "" | "short_link_disabled" | "convert_disabled";
    defaultTtlDays: number;
    slidingRenewal: boolean;
  };
  remoteConfigs?: RemoteConfigGroup[];
  defaultRemoteConfig?: string;
  announcements?: PublicAnnouncement[];
}

type ToastTone = "ok" | "err" | "warn";
type ThemeOption = {
  value: "system" | "light" | "dark";
  label: string;
  icon: typeof Monitor;
};

const THEME_OPTIONS = computed<ThemeOption[]>(() => [
  { value: "system", label: t("跟随系统"), icon: Monitor },
  { value: "light", label: t("浅色"), icon: Sun },
  { value: "dark", label: t("深色"), icon: Moon },
]);

const targetGroups = computed(() => targetOptionGroups());

const ADVANCED_TEXT_FIELDS = [
  "includeRemarks",
  "excludeRemarks",
  "rename",
  "filename",
  "devid",
  "interval",
] as const;
const ADVANCED_FLAG_FIELDS = [
  "nodeList",
  "emoji",
  "insert",
  "udp",
  "xudp",
  "tfo",
  "sort",
  "appendType",
  "tls13",
  "expand",
  "scv",
  "fdn",
  "newName",
  "clashDoh",
  "surgeDoh",
  "singboxIpv6",
] as const;
const DEFAULT_FORM_VALUES = createDefaultForm();

const config = reactive<PublicConfig>({
  brandName: "Subgate",
  brandIcon: "",
  convertEnabled: true,
  shortLink: {
    enabled: true,
    serviceEnabled: true,
    disabledReason: "",
    defaultTtlDays: 90,
    slidingRenewal: true,
  },
});
const form = reactive<ConverterForm>(createDefaultForm());
const remoteConfigGroups = ref<RemoteConfigGroup[]>([]);
const defaultRemoteConfig = ref("");
const errors = reactive<Record<string, string>>({});
const activeFeature = ref<"convert" | "inspect">(
  typeof window !== "undefined" && window.location.hash.replace(/^#\/?/, "") === "inspect"
    ? "inspect"
    : "convert",
);
const featureTabConvert = ref<HTMLButtonElement | null>(null);
const featureTabInspect = ref<HTMLButtonElement | null>(null);
const resultCardRef = ref<HTMLElement | null>(null);
const advancedOpen = ref(false);
const resetConfirmOpen = ref(false);
const serviceVersion = ref("");
const versionProvider = ref("");
const currentYear = new Date().getFullYear();
const longUrl = ref("");
const longPath = ref("");
const shortUrl = ref("");
const shortPath = ref("");
const shortExpiresAt = ref<number | null>(null);
const shortTtlDays = ref<number | null>(null);
const shortError = ref("");
const creatingShort = ref(false);
const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();
const parseOpen = ref(false);
const safetyNoticeOpen = ref(false);
const parseInput = ref("");
const parseError = ref("");
const lastInspectReport = ref<RuleInspection | null>(null);
const lastInspectKey = ref("");
const remoteInspectMounted = ref(false);
const remoteInspectOpen = ref(false);
const remoteInspectLoading = ref(false);
const remoteInspectReport = ref<RuleInspection | null>(null);

type PubSelectControl = {
  toggleMenu?: (event?: Event) => void;
  blur?: () => void;
};
const targetSelectRef = ref<PubSelectControl | null>(null);
const remoteSelectRef = ref<PubSelectControl | null>(null);
const resetTriggerRef = ref<ComponentPublicInstance | null>(null);
const resetCancelRef = ref<ComponentPublicInstance | null>(null);
const targetMenuOpen = ref(false);
const remoteMenuOpen = ref(false);
let remotePointerIsTouch = false;

function stopSelectTriggerEvent(event: Event) {
  event.preventDefault();
  event.stopPropagation();
}

// 触屏设备首次点击只展开选项，不聚焦文本输入框；展开后再手动点击输入区域才允许弹出输入法。
function remoteSelectAllowsInput(target: Element | null, isTouch: boolean) {
  const onInput = Boolean(target?.closest(".el-select__input"));
  return onInput && (!isTouch || remoteMenuOpen.value);
}

function handleTargetSelectPointerDown(event: PointerEvent) {
  event.preventDefault();
}

function handleRemoteSelectPointerDown(event: PointerEvent) {
  const target = event.target as Element | null;
  remotePointerIsTouch = event.pointerType === "touch";
  if (remoteSelectAllowsInput(target, remotePointerIsTouch)) return;
  event.preventDefault();
}

function handleTargetSelectClick(event: MouseEvent) {
  stopSelectTriggerEvent(event);
  const wasOpen = targetMenuOpen.value;
  if (!wasOpen && remoteMenuOpen.value) remoteSelectRef.value?.blur?.();
  targetSelectRef.value?.toggleMenu?.(event);
  if (wasOpen) targetSelectRef.value?.blur?.();
}

function handleRemoteSelectClick(event: MouseEvent) {
  const isTouch = remotePointerIsTouch;
  const target = event.target as Element | null;
  if (remoteSelectAllowsInput(target, isTouch)) return;
  stopSelectTriggerEvent(event);
  const wasOpen = remoteMenuOpen.value;
  if (!wasOpen && targetMenuOpen.value) targetSelectRef.value?.blur?.();
  remoteSelectRef.value?.toggleMenu?.(event);
  if (wasOpen) remoteSelectRef.value?.blur?.();
}

function blurSelectAfterPick(select: PubSelectControl | null) {
  void nextTick(() => select?.blur?.());
}

const origin = window.location.origin;
const brandName = computed(() => config.brandName.trim() || "Subgate");
const brandIconSrc = computed(() => config.brandIcon.trim() || defaultBrandIcon);
const usingDefaultBrandIcon = computed(() => !config.brandIcon.trim());
const currentTheme = computed(
  () =>
    THEME_OPTIONS.value.find((option) => option.value === themePreference.value) ??
    THEME_OPTIONS.value[0]!,
);
const currentThemeTitle = computed(() =>
  t("当前主题：{theme}，点击切换", { theme: currentTheme.value.label }),
);

const NOTICE_DISMISS_STORAGE_KEY = "sg_notice_dismissals";
const NOTICE_VISIBLE_LIMIT = 3;
const notices = ref<PublicAnnouncement[]>([]);
const noticeHtml = ref<Record<string, string>>({});
const dismissedNotices = ref<Record<string, string>>(readNoticeDismissals());
const noticesExpanded = ref(false);
let noticeRenderToken = 0;

const visibleNotices = computed(() =>
  notices.value.filter(
    (notice) => !(notice.dismissible && dismissedNotices.value[notice.id] === notice.revision),
  ),
);
const hiddenNoticeCount = computed(() =>
  Math.max(0, visibleNotices.value.length - NOTICE_VISIBLE_LIMIT),
);
const shownNotices = computed(() =>
  noticesExpanded.value
    ? visibleNotices.value
    : visibleNotices.value.slice(0, NOTICE_VISIBLE_LIMIT),
);

function readNoticeDismissals(): Record<string, string> {
  try {
    const raw = window.localStorage.getItem(NOTICE_DISMISS_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const result: Record<string, string> = {};
    for (const [id, revision] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof revision === "string" && revision) result[id] = revision;
    }
    return result;
  } catch {
    return {};
  }
}

function persistNoticeDismissals(next: Record<string, string>) {
  try {
    window.localStorage.setItem(NOTICE_DISMISS_STORAGE_KEY, JSON.stringify(next));
  } catch {
    // 隐私模式等场景下无法写入，忽略即可。
  }
}

function pruneNoticeDismissals(list: PublicAnnouncement[]) {
  const next: Record<string, string> = {};
  for (const [id, revision] of Object.entries(dismissedNotices.value)) {
    const notice = list.find((item) => item.id === id);
    if (notice && notice.revision === revision) next[id] = revision;
  }
  if (Object.keys(next).length === Object.keys(dismissedNotices.value).length) return;
  dismissedNotices.value = next;
  persistNoticeDismissals(next);
}

function dismissNotice(notice: PublicAnnouncement) {
  if (!notice.dismissible) return;
  const next = { ...dismissedNotices.value, [notice.id]: notice.revision };
  dismissedNotices.value = next;
  persistNoticeDismissals(next);
}

function normalizeNoticeLevel(raw: unknown): AnnouncementLevel {
  return raw === "success" || raw === "warning" || raw === "danger" ? raw : "info";
}

function noticeIcon(level: AnnouncementLevel) {
  if (level === "success") return CircleCheck;
  if (level === "warning") return TriangleAlert;
  if (level === "danger") return CircleAlert;
  return Info;
}

function noticeRole(level: AnnouncementLevel): "alert" | "status" {
  return level === "danger" ? "alert" : "status";
}

// 公告正文按 Markdown 渲染；渲染器只在确有公告时按需加载，避免影响首屏。
async function hydrateNoticeHtml(list: PublicAnnouncement[]): Promise<void> {
  const token = ++noticeRenderToken;
  if (list.length === 0) {
    noticeHtml.value = {};
    return;
  }
  try {
    const { renderMarkdown } = await import("../shared/markdown");
    if (token !== noticeRenderToken) return;
    const next: Record<string, string> = {};
    for (const notice of list) next[notice.id] = renderMarkdown(notice.content);
    noticeHtml.value = next;
  } catch {
    if (token === noticeRenderToken) noticeHtml.value = {};
  }
}

function formatNoticeTime(ms: number): string {
  return new Date(ms).toLocaleString(localeTag(), {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

function toggleNoticesExpanded() {
  noticesExpanded.value = !noticesExpanded.value;
}

const remoteConfigValue = computed({
  get: () => form.remoteConfig ?? "",
  set: (value: string | undefined | null) => {
    const next = (value ?? "").trim();
    if (!next) return;
    form.remoteConfig = next;
  },
});
const remoteConfigCustom = computed(() => {
  const value = (form.remoteConfig ?? "").trim();
  if (!value) return "";
  const preset = remoteConfigGroups.value.some((group) =>
    group.options.some((option) => option.value === value),
  );
  return preset ? "" : value;
});
const selectedRemoteLabel = computed(() => {
  const value = (form.remoteConfig ?? "").trim();
  if (!value) return "";
  for (const group of remoteConfigGroups.value) {
    const option = group.options.find((item) => item.value === value);
    if (option) return option.label;
  }
  return "";
});
const canInspectSelectedRemote = computed(() => Boolean((form.remoteConfig ?? "").trim()));

function remoteTagsForValue(value: unknown): RemoteConfigTag[] {
  const target = String(value ?? "");
  if (!target) return [];
  for (const group of remoteConfigGroups.value) {
    const option = group.options.find((item) => item.value === target);
    if (option) return option.tags ?? [];
  }
  return [];
}
const targetTagsByKey = computed(
  () => new Map(TARGET_OPTIONS.map((option) => [option.key, option.tags ?? []])),
);
function targetTagsForValue(value: unknown): RemoteConfigTag[] {
  return targetTagsByKey.value.get(String(value ?? "")) ?? [];
}
const advancedActiveCount = computed(() => {
  let count = 0;
  for (const key of ADVANCED_TEXT_FIELDS) {
    if (form[key].trim()) count++;
  }
  for (const key of ADVANCED_FLAG_FIELDS) {
    if (form[key] !== DEFAULT_FORM_VALUES[key]) count++;
  }
  return count;
});
const isDefaultForm = computed(() => {
  if (form.sourceSubUrl.trim()) return false;
  if (form.targetKey !== DEFAULT_FORM_VALUES.targetKey) return false;
  if ((form.remoteConfig ?? "").trim() !== defaultRemoteConfig.value.trim()) return false;
  for (const key of ADVANCED_TEXT_FIELDS) {
    if (form[key].trim()) return false;
  }
  for (const key of ADVANCED_FLAG_FIELDS) {
    if (form[key] !== DEFAULT_FORM_VALUES[key]) return false;
  }
  return true;
});
const longStale = computed(
  () => Boolean(longPath.value) && longPath.value !== buildSubPath(form),
);
const shortStale = computed(
  () => Boolean(shortPath.value) && shortPath.value !== buildSubPath(form),
);
const shortRenewalHint = computed(() => {
  const days = shortTtlDays.value ?? config.shortLink.defaultTtlDays;
  return config.shortLink.slidingRenewal
    ? t("访问后自动顺延 {days} 天", { days })
    : t("固定 {days} 天，不自动续期", { days });
});
const outputReady = computed(() => Boolean(longUrl.value || shortUrl.value));

function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]!);
  return btoa(binary);
}

const activeImportUrl = computed(() => shortUrl.value || longUrl.value);
const importProfileName = computed(() => form.filename.trim() || brandName.value || "Subgate");
const qrData = computed(() =>
  activeImportUrl.value ? generateQrSvg(activeImportUrl.value) : null,
);

interface QuickImportItem {
  key: string;
  label: string;
  href: string;
  external?: boolean;
  matched: boolean;
}

const quickImportItems = computed<QuickImportItem[]>(() => {
  const url = activeImportUrl.value;
  if (!url) return [];
  const name = importProfileName.value;
  const encUrl = encodeURIComponent(url);
  const encName = encodeURIComponent(name);
  const clashItem: QuickImportItem = {
    key: "clash",
    label: "Clash / Verge",
    href: `clash://install-config?url=${encUrl}&name=${encName}`,
    matched: form.targetKey === "clash" || form.targetKey === "clashr",
  };
  const shadowrocketItem: QuickImportItem = {
    key: "shadowrocket",
    label: "Shadowrocket",
    href: `sub://${utf8ToBase64(url)}#${encName}`,
    matched: form.targetKey === "mixed",
  };
  const singboxItem: QuickImportItem = {
    key: "singbox",
    label: "Sing-Box",
    href: `sing-box://import-remote-profile?url=${encUrl}#${encName}`,
    matched: form.targetKey === "singbox",
  };
  const openItem: QuickImportItem = {
    key: "open",
    label: t("浏览器打开"),
    href: url,
    external: true,
    matched: false,
  };
  if (form.targetKey.startsWith("surge")) {
    return [
      {
        key: "surge",
        label: "Surge",
        href: `surge:///install-config?url=${encUrl}`,
        matched: true,
      },
      clashItem,
      shadowrocketItem,
      openItem,
    ];
  }
  if (form.targetKey === "loon") {
    return [
      {
        key: "loon",
        label: "Loon",
        href: `loon://import?sub=${encUrl}`,
        matched: true,
      },
      clashItem,
      shadowrocketItem,
      openItem,
    ];
  }
  if (form.targetKey === "quanx") {
    const resource = JSON.stringify({ server_remote: [`${url}, tag=${name}`] });
    return [
      {
        key: "quanx",
        label: "Quantumult X",
        href: `quantumult-x:///add-resource?remote-resource=${encodeURIComponent(resource)}`,
        matched: true,
      },
      clashItem,
      shadowrocketItem,
      openItem,
    ];
  }
  return [clashItem, shadowrocketItem, singboxItem, openItem];
});
const canReset = computed(
  () =>
    !isDefaultForm.value ||
    outputReady.value ||
    Boolean(shortError.value) ||
    Object.keys(errors).length > 0,
);
const shortLinkAvailable = computed(
  () => config.convertEnabled && config.shortLink.enabled,
);
const convertBlockedReason = computed(() =>
  config.convertEnabled ? "" : t("订阅转换接口已关闭，暂不可生成订阅链接"),
);
const shortLinkBlockedReason = computed(() => {
  if (shortLinkAvailable.value) return "";
  if (config.shortLink.disabledReason === "convert_disabled") {
    return t("订阅转换接口已关闭，短链服务暂不可用");
  }
  return t("短链服务已关闭");
});
const serviceNotice = computed(() => {
  if (!config.convertEnabled) {
    return config.shortLink.serviceEnabled
      ? t("订阅转换接口已关闭，暂时无法生成订阅链接与短链。")
      : t("订阅转换接口与短链服务均已关闭，暂时无法生成订阅链接与短链。");
  }
  if (!config.shortLink.enabled) {
    return t("短链服务已关闭，仅可生成订阅链接。");
  }
  return "";
});

function notify(message: string, tone: ToastTone = "ok") {
  ElMessage({
    message,
    type: tone === "err" ? "error" : tone === "warn" ? "warning" : "success",
    duration: tone === "err" ? 5000 : tone === "warn" ? 4500 : 3200,
    grouping: true,
    showClose: true,
    customClass: "st-el-message",
  });
}

const importFallbackClient = ref("");
let cancelImportWatch: (() => void) | null = null;

function clearImportFallback() {
  cancelImportWatch?.();
  cancelImportWatch = null;
  importFallbackClient.value = "";
}

function handleQuickImportClick(event: MouseEvent, item: QuickImportItem) {
  if (
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey ||
    event.button !== 0 ||
    item.external ||
    !isCustomProtocolUrl(item.href)
  ) {
    return;
  }
  clearImportFallback();
  cancelImportWatch = watchClientImportFallback(() => {
    cancelImportWatch = null;
    importFallbackClient.value = item.label;
    notify(
      t("未能唤起 {client}，请确认已安装客户端，或复制链接手动导入", {
        client: item.label,
      }),
      "warn",
    );
  });
}

watch(activeImportUrl, clearImportFallback);
onBeforeUnmount(clearImportFallback);

function switchFeature(next: "convert" | "inspect") {
  activeFeature.value = next;
  if (typeof window !== "undefined") {
    const nextHash = next === "inspect" ? "#inspect" : "";
    const targetUrl = `${window.location.pathname}${window.location.search}${nextHash}`;
    if (`${window.location.pathname}${window.location.search}${window.location.hash}` !== targetUrl) {
      window.history.replaceState(null, "", targetUrl);
    }
  }
}

function onBrandClick(event: MouseEvent) {
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) {
    return;
  }
  event.preventDefault();
  switchFeature("convert");
  window.scrollTo({ top: 0, behavior: "smooth" });
}

async function inspectSelectedRemote() {
  const url = (form.remoteConfig ?? "").trim();
  if (!url || remoteInspectLoading.value) return;
  remoteInspectLoading.value = true;
  try {
    const res = await fetch("/api/public/rules/inspect", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        "Accept-Language": acceptLanguage(),
      },
      body: JSON.stringify({ url, name: selectedRemoteLabel.value || undefined }),
    });
    const data = (await res.json().catch(() => ({}))) as RuleInspection & { error?: unknown };
    if (!res.ok) {
      throw new Error(
        typeof data.error === "string"
          ? data.error
          : t("请求失败（状态码 {status}）", { status: res.status }),
      );
    }
    if (typeof data.targetKind !== "string") {
      throw new Error(t("未知错误"));
    }
    remoteInspectReport.value = data;
    remoteInspectMounted.value = true;
    remoteInspectOpen.value = true;
  } catch (error) {
    const message = error instanceof Error ? error.message : t("未知错误");
    notify(t("规则检验失败：{error}", { error: message }), "err");
  } finally {
    remoteInspectLoading.value = false;
  }
}

function scrollResultIntoView() {
  if (typeof window === "undefined") return;
  void nextTick(() => {
    resultCardRef.value?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  });
}

function onFeatureTabsKeydown(event: KeyboardEvent) {
  let next: "convert" | "inspect";
  switch (event.key) {
    case "ArrowRight":
    case "ArrowDown":
      next = activeFeature.value === "convert" ? "inspect" : "convert";
      break;
    case "ArrowLeft":
    case "ArrowUp":
      next = activeFeature.value === "inspect" ? "convert" : "inspect";
      break;
    case "Home":
      next = "convert";
      break;
    case "End":
      next = "inspect";
      break;
    default:
      return;
  }
  event.preventDefault();
  switchFeature(next);
  const tab = next === "convert" ? featureTabConvert.value : featureTabInspect.value;
  tab?.focus();
}

function clearErrors() {
  for (const key of Object.keys(errors)) delete errors[key];
}

function resetResult() {
  longUrl.value = "";
  longPath.value = "";
  shortUrl.value = "";
  shortPath.value = "";
  shortExpiresAt.value = null;
  shortTtlDays.value = null;
  shortError.value = "";
  clearCopyFeedback();
}

function applyForm(next: ConverterForm) {
  clearErrors();
  Object.assign(form, next);
  resetResult();
}

function resetForm() {
  const next = createDefaultForm();
  next.remoteConfig = defaultRemoteConfig.value;
  applyForm(next);
  advancedOpen.value = false;
  notify(t("已重置为默认参数"));
}

function focusResetControl(control: ComponentPublicInstance | null) {
  const el = control?.$el;
  if (el instanceof HTMLElement) el.focus({ preventScroll: true });
}

function focusResetCancel() {
  focusResetControl(resetCancelRef.value);
}

function cancelResetConfirm() {
  resetConfirmOpen.value = false;
  void nextTick(() => focusResetControl(resetTriggerRef.value));
}

function confirmReset() {
  resetConfirmOpen.value = false;
  resetForm();
}

watch(canReset, (value) => {
  if (!value) resetConfirmOpen.value = false;
});

function ensureValid(): boolean {
  clearErrors();
  const next = validateConverterForm(form);
  Object.assign(errors, next);
  if (Object.keys(next).length > 0) {
    notify(Object.values(next)[0] ?? t("请检查填写内容"), "err");
    if (next.sourceSubUrl) {
      advancedOpen.value = false;
    }
    if (next.interval) advancedOpen.value = true;
    return false;
  }
  return true;
}

async function copyText(text: string, label: string, key: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(key);
    notify(t("已复制{label}", { label }));
  } catch {
    notify(t("复制失败，请手动复制"), "err");
  }
}

async function generateLong() {
  if (!config.convertEnabled) {
    notify(t("订阅转换接口已关闭，无法生成订阅链接"), "err");
    return;
  }
  if (!ensureValid()) return;
  const path = buildSubPath(form);
  longPath.value = path;
  longUrl.value = `${origin}${path}`;
  if (shortPath.value && shortPath.value !== path) {
    shortUrl.value = "";
    shortPath.value = "";
    shortExpiresAt.value = null;
    shortTtlDays.value = null;
  }
  notify(t("订阅链接已生成"));
  scrollResultIntoView();
}

async function generateShort() {
  if (creatingShort.value) return;
  if (!shortLinkAvailable.value) {
    notify(shortLinkBlockedReason.value || t("短链功能已关闭，无法生成"), "err");
    return;
  }
  if (!ensureValid()) return;
  creatingShort.value = true;
  shortError.value = "";
  try {
    const path = buildSubPath(form);
    longPath.value = path;
    longUrl.value = `${origin}${path}`;
    const res = await fetch("/api/public/short-links", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        "Accept-Language": acceptLanguage(),
      },
      body: JSON.stringify({ targetPath: path }),
    });
    const data = (await res.json().catch(() => ({}))) as {
      code?: unknown;
      path?: unknown;
      expiresAt?: unknown;
      ttlDays?: unknown;
      reused?: unknown;
      error?: unknown;
    };
    if (!res.ok) {
      throw new Error(
        typeof data.error === "string"
          ? data.error
          : t("短链生成失败（{status}）", { status: res.status }),
      );
    }
    if (typeof data.path !== "string" || !data.path.startsWith("/d/")) {
      throw new Error(t("短链生成失败，请稍后重试"));
    }
    const reused = data.reused === true;
    clearCopyFeedback();
    shortPath.value = path;
    shortUrl.value = `${origin}${data.path}`;
    shortExpiresAt.value = typeof data.expiresAt === "number" ? data.expiresAt : null;
    shortTtlDays.value =
      typeof data.ttlDays === "number" ? data.ttlDays : config.shortLink.defaultTtlDays;
    notify(reused ? t("已复用现有短链") : t("短链已生成"));
    scrollResultIntoView();
  } catch (error) {
    shortError.value = error instanceof Error ? error.message : t("短链生成失败，请稍后重试");
    notify(shortError.value, "err");
  } finally {
    creatingShort.value = false;
  }
}

async function generateRecommended() {
  if (!config.convertEnabled) {
    notify(t("订阅转换接口已关闭，无法生成订阅链接"), "err");
    return;
  }
  if (shortLinkAvailable.value) {
    await generateShort();
  } else {
    await generateLong();
  }
}

function openParse() {
  parseInput.value = "";
  parseError.value = "";
  parseOpen.value = true;
}

function closeParse() {
  parseOpen.value = false;
}

function confirmParse() {
  try {
    const next = parseSubPath(parseInput.value);
    if (!next.remoteConfig.trim() && defaultRemoteConfig.value) {
      next.remoteConfig = defaultRemoteConfig.value;
    }
    applyForm(next);
    parseOpen.value = false;
    notify(t("已解析，参数已填入表单"));
  } catch (error) {
    parseError.value = error instanceof Error ? error.message : t("解析失败，请检查链接");
  }
}

function formatDateTime(ms: number | null): string {
  if (ms === null) return "—";
  return new Intl.DateTimeFormat(localeTag(), {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(ms));
}

function cycleTheme(event: MouseEvent) {
  const order = ["system", "light", "dark"] as const;
  const current = getRequestedThemePreference();
  const index = order.indexOf(current);
  const next = order[(index + 1) % order.length]!;
  setThemePreference(next, event);
}

function parseVersionEndpoint(raw: string): { version: string; provider: string } {
  const line = raw.trim().split(/\r?\n/)[0]?.trim() ?? "";
  const match = /^subgate\s+(\S+)(?:\s+provided by\s+(.+))?$/i.exec(line);
  if (match) {
    return { version: match[1] ?? "", provider: (match[2] ?? "").trim() };
  }
  return { version: line, provider: "" };
}

async function loadServiceVersion() {
  try {
    const res = await fetch("/version", {
      headers: { Accept: "text/plain", "Accept-Language": acceptLanguage() },
      cache: "no-store",
    });
    if (!res.ok) return;
    const parsed = parseVersionEndpoint(await res.text());
    serviceVersion.value = parsed.version;
    versionProvider.value = parsed.provider;
    const attributionVersion = parsed.version.replace(/^v/i, "");
    installProjectAttribution(attributionVersion || parsed.version, {
      metaDescription: () => t("在线订阅转换与本站短链工具"),
    });
  } catch {
    // Hide footer metadata when the public version endpoint is unavailable.
  }
}

function applyBrand() {
  const name = config.brandName.trim() || "Subgate";
  document.title =
    activeFeature.value === "inspect"
      ? t("{name} · 规则检验", { name })
      : t("{name} · 订阅转换", { name });
  const description = document.head.querySelector<HTMLMetaElement>('meta[name="description"]');
  if (description) description.content = t("在线订阅转换与本站短链工具");
  const href = config.brandIcon.trim() || defaultBrandIcon;
  let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
  if (!link) {
    link = document.createElement("link");
    link.rel = "icon";
    document.head.appendChild(link);
  }
  if (href.startsWith("data:")) {
    link.removeAttribute("type");
  } else if (/\.svg(?:[?#]|$)/i.test(href)) {
    link.type = "image/svg+xml";
  } else {
    link.type = "image/png";
  }
  link.href = href;
}

watch([locale, activeFeature], () => applyBrand());

onMounted(async () => {
  void loadServiceVersion();
  try {
    const res = await fetch("/api/public/config", {
      headers: { Accept: "application/json", "Accept-Language": acceptLanguage() },
    });
    if (res.ok) {
      const data = (await res.json()) as Partial<PublicConfig>;
      if (typeof data.brandName === "string") config.brandName = data.brandName;
      if (typeof data.brandIcon === "string") config.brandIcon = data.brandIcon;
      if (typeof data.convertEnabled === "boolean") config.convertEnabled = data.convertEnabled;
      if (Array.isArray(data.announcements)) {
        notices.value = data.announcements
          .filter(
            (item) =>
              item &&
              typeof item.id === "string" &&
              typeof item.title === "string" &&
              typeof item.content === "string",
          )
          .map((item) => ({
            id: item.id,
            title: item.title,
            content: item.content,
            level: normalizeNoticeLevel(item.level),
            dismissible: item.dismissible !== false,
            revision: typeof item.revision === "string" ? item.revision : "",
            endsAt: typeof item.endsAt === "number" ? item.endsAt : null,
          }));
        pruneNoticeDismissals(notices.value);
        void hydrateNoticeHtml(notices.value);
      }
      if (data.shortLink && typeof data.shortLink === "object") {
        if (typeof data.shortLink.enabled === "boolean") {
          config.shortLink.enabled = data.shortLink.enabled;
        }
        if (typeof data.shortLink.serviceEnabled === "boolean") {
          config.shortLink.serviceEnabled = data.shortLink.serviceEnabled;
        }
        if (
          data.shortLink.disabledReason === "" ||
          data.shortLink.disabledReason === "short_link_disabled" ||
          data.shortLink.disabledReason === "convert_disabled"
        ) {
          config.shortLink.disabledReason = data.shortLink.disabledReason;
        }
        if (typeof data.shortLink.defaultTtlDays === "number") {
          config.shortLink.defaultTtlDays = data.shortLink.defaultTtlDays;
        }
        if (typeof data.shortLink.slidingRenewal === "boolean") {
          config.shortLink.slidingRenewal = data.shortLink.slidingRenewal;
        }
      }
      if (Array.isArray(data.remoteConfigs)) {
        remoteConfigGroups.value = data.remoteConfigs
          .filter((group) => group && typeof group.label === "string" && Array.isArray(group.options))
          .map((group) => ({
            label: group.label,
            options: group.options.filter(
              (option) =>
                option &&
                typeof option.label === "string" &&
                typeof option.value === "string" &&
                option.label.trim().length > 0 &&
                option.value.trim().length > 0,
            ),
          }))
          .filter((group) => group.label.trim().length > 0 && group.options.length > 0);
      }
      defaultRemoteConfig.value =
        typeof data.defaultRemoteConfig === "string"
          ? data.defaultRemoteConfig
          : (remoteConfigGroups.value[0]?.options[0]?.value ?? "");
      if (!form.remoteConfig.trim() && defaultRemoteConfig.value) {
        form.remoteConfig = defaultRemoteConfig.value;
      }
    }
  } catch {
    // Fall back to safe defaults when the bootstrap request fails.
  }
  applyBrand();
});

</script>

<template>
  <div class="pub-page">
    <header class="pub-header-bar">
      <div class="pub-topbar">
        <a
          class="pub-brand"
          href="/"
          :aria-label="t('返回订阅转换首页')"
          @click="onBrandClick"
        >
          <span
            class="pub-brand-mark"
            :class="{ 'is-default': usingDefaultBrandIcon }"
            aria-hidden="true"
          >
            <img :src="brandIconSrc" alt="" />
          </span>
          <span class="pub-brand-name">{{ brandName }}</span>
        </a>

        <div class="pub-topbar-actions">
          <LocaleToggle />
          <el-button
            class="pub-theme-btn"
            :icon="currentTheme.icon"
            :title="currentThemeTitle"
            :aria-label="currentThemeTitle"
            @click="cycleTheme"
          >
            <span class="pub-theme-label">{{ currentTheme.label }}</span>
          </el-button>
        </div>
      </div>
    </header>

    <div class="pub-shell">
      <nav
        class="pub-seg-nav"
        role="tablist"
        :aria-label="t('功能切换')"
        @keydown="onFeatureTabsKeydown"
      >
        <span
          class="pub-seg-nav__thumb"
          :style="{
            transform: activeFeature === 'inspect' ? 'translate3d(100%, 0, 0)' : 'translate3d(0, 0, 0)',
          }"
          aria-hidden="true"
        />
        <button
          id="pub-tab-convert"
          ref="featureTabConvert"
          type="button"
          role="tab"
          class="pub-seg-nav__tab"
          :class="{ 'is-active': activeFeature === 'convert' }"
          :aria-selected="activeFeature === 'convert'"
          aria-controls="pub-panel-convert"
          :tabindex="activeFeature === 'convert' ? 0 : -1"
          @click="switchFeature('convert')"
        >
          <ArrowLeftRight aria-hidden="true" />
          <span>{{ t("订阅转换") }}</span>
        </button>
        <button
          id="pub-tab-inspect"
          ref="featureTabInspect"
          type="button"
          role="tab"
          class="pub-seg-nav__tab"
          :class="{ 'is-active': activeFeature === 'inspect' }"
          :aria-selected="activeFeature === 'inspect'"
          aria-controls="pub-panel-inspect"
          :tabindex="activeFeature === 'inspect' ? 0 : -1"
          @click="switchFeature('inspect')"
        >
          <ScanSearch aria-hidden="true" />
          <span>{{ t("规则检验") }}</span>
        </button>
      </nav>

      <section
        v-if="shownNotices.length > 0"
        class="pub-notices"
        :aria-label="t('站点公告')"
      >
        <article
          v-for="notice in shownNotices"
          :key="notice.id"
          class="pub-notice"
          :class="`pub-notice--${notice.level}`"
          :role="noticeRole(notice.level)"
        >
          <span class="pub-notice-icon" aria-hidden="true">
            <component :is="noticeIcon(notice.level)" />
          </span>
          <div class="pub-notice-main">
            <h2 class="pub-notice-title">{{ notice.title }}</h2>
            <div class="pub-notice-body">
              <div
                v-if="noticeHtml[notice.id]"
                class="pub-notice-md"
                v-html="noticeHtml[notice.id]"
              />
              <p v-else class="pub-notice-plain">{{ notice.content }}</p>
            </div>
            <p v-if="notice.endsAt" class="pub-notice-meta">
              {{ t("有效期至 {time}", { time: formatNoticeTime(notice.endsAt) }) }}
            </p>
          </div>
          <button
            v-if="notice.dismissible"
            type="button"
            class="pub-notice-close"
            :title="t('关闭公告')"
            :aria-label="t('关闭公告')"
            @click="dismissNotice(notice)"
          >
            <X aria-hidden="true" />
          </button>
        </article>
        <button
          v-if="hiddenNoticeCount > 0"
          type="button"
          class="pub-notices-more"
          :aria-expanded="noticesExpanded"
          @click="toggleNoticesExpanded"
        >
          {{ noticesExpanded ? t("收起公告") : t("展开其余 {count} 条公告", { count: hiddenNoticeCount }) }}
        </button>
      </section>

      <div class="pub-content">
        <TabPanelTransition>
          <main
            v-if="activeFeature === 'convert'"
            key="convert"
            id="pub-panel-convert"
            class="pub-workbench"
            role="tabpanel"
            aria-labelledby="pub-tab-convert"
          >
            <el-card shadow="never" class="pub-card pub-sheet">
              <header class="pub-sheet-head">
                <div class="pub-sheet-head__copy">
                  <h1 class="pub-sheet-title">{{ t("在线订阅转换") }}</h1>
                  <p class="pub-sheet-desc">
                    {{ t("粘贴订阅或节点链接，按目标客户端与规则配置生成短链或完整地址") }}
                  </p>
                </div>
                <div class="pub-sheet-actions">
                  <el-button
                    native-type="button"
                    class="pub-util-btn"
                    :icon="ClipboardPaste"
                    @click="openParse"
                  >
                    {{ t("解析链接") }}
                  </el-button>
                  <el-popover
                    v-model:visible="resetConfirmOpen"
                    :disabled="!canReset"
                    trigger="click"
                    placement="bottom-end"
                    :width="300"
                    :hide-after="0"
                    :title="t('重置当前配置？')"
                    role="dialog"
                    :offset="POPUP_OFFSET"
                    popper-class="pub-reset-popper"
                    @after-enter="focusResetCancel"
                  >
                    <template #reference>
                      <el-button
                        ref="resetTriggerRef"
                        class="pub-util-btn"
                        :icon="RotateCcw"
                        :disabled="!canReset"
                        :title="t('重置为默认参数')"
                        :aria-label="t('重置为默认参数')"
                        native-type="button"
                        @keydown.esc.stop="cancelResetConfirm"
                      >
                        {{ t("重置") }}
                      </el-button>
                    </template>
                    <div class="pub-reset-confirm" @keydown.esc.stop.prevent="cancelResetConfirm">
                      <p class="pub-reset-confirm__desc">
                        {{ t("将清空订阅链接，恢复默认生成类型与高级参数，并清除已生成的链接。") }}
                      </p>
                      <div class="pub-reset-confirm__actions">
                        <el-button
                          ref="resetCancelRef"
                          class="pub-reset-confirm__cancel"
                          native-type="button"
                          @click="cancelResetConfirm"
                        >
                          {{ t("取消") }}
                        </el-button>
                        <el-button
                          class="pub-reset-confirm__confirm"
                          native-type="button"
                          @click="confirmReset"
                        >
                          {{ t("确认重置") }}
                        </el-button>
                      </div>
                    </div>
                  </el-popover>
                </div>
              </header>

              <form class="pub-sheet-form" novalidate @submit.prevent="generateRecommended">
                <div class="pub-sheet-body">
                  <div class="pub-field pub-field--source">
                    <div class="pub-label-row">
                      <label class="pub-label" for="source-url">{{ t("订阅链接") }}</label>
                      <span class="pub-label-hint">
                        {{ t("每行一个链接，或用") }} <code>|</code> {{ t("分隔") }}
                      </span>
                    </div>
                    <PubTextarea
                      id="source-url"
                      v-model="form.sourceSubUrl"
                      :rows="3"
                      class="pub-source-input"
                      :class="{ 'is-invalid': errors.sourceSubUrl }"
                      :aria-invalid="Boolean(errors.sourceSubUrl)"
                      aria-describedby="source-url-error"
                      :placeholder="t('粘贴订阅链接或单节点链接')"
                      spellcheck="false"
                      autocomplete="off"
                    />
                    <el-text
                      v-if="errors.sourceSubUrl"
                      id="source-url-error"
                      type="danger"
                      size="small"
                      class="pub-error"
                    >
                      {{ errors.sourceSubUrl }}
                    </el-text>
                  </div>

                  <div class="pub-primary-grid">
                    <div class="pub-field">
                      <div class="pub-label-row">
                        <label class="pub-label" for="target-type" @click.prevent>{{ t("生成类型") }}</label>
                      </div>
                      <div
                        class="pub-select-host"
                        @click.capture="handleTargetSelectClick"
                        @pointerdown.capture="handleTargetSelectPointerDown"
                      >
                        <el-select
                          id="target-type"
                          ref="targetSelectRef"
                          v-model="form.targetKey"
                          class="pub-select"
                          :class="{ 'is-invalid': errors.targetKey, 'is-open': targetMenuOpen }"
                          :aria-invalid="Boolean(errors.targetKey)"
                          fit-input-width
                          :placeholder="t('选择生成类型')"
                          :offset="POPUP_OFFSET"
                          popper-class="pub-select-popper pub-select-popper--target"
                          @visible-change="targetMenuOpen = $event"
                          @change="blurSelectAfterPick(targetSelectRef)"
                        >
                          <template #label="{ label, value }">
                            <span class="pub-target-selected">
                              <span class="pub-target-selected__label">{{ label }}</span>
                              <span v-if="targetTagsForValue(value).length" class="pub-remote-tags">
                                <span
                                  v-for="(tag, tagIndex) in targetTagsForValue(value)"
                                  :key="`${tagIndex}-${tag.text}`"
                                  class="pub-remote-tag"
                                  :style="tagStyle(tag.color)"
                                >
                                  {{ tag.text }}
                                </span>
                              </span>
                            </span>
                          </template>
                          <el-option-group
                            v-for="group in targetGroups"
                            :key="group.key"
                            :label="group.label"
                          >
                            <el-option
                              v-for="option in group.options"
                              :key="option.key"
                              :label="option.label"
                              :value="option.key"
                            >
                              <span class="pub-target-option">
                                <span class="pub-target-option__label">{{ option.label }}</span>
                                <span v-if="option.tags?.length" class="pub-remote-tags">
                                  <span
                                    v-for="(tag, tagIndex) in option.tags"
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
                      <el-text v-if="errors.targetKey" type="danger" size="small" class="pub-error">
                        {{ errors.targetKey }}
                      </el-text>
                    </div>

                    <div class="pub-field">
                      <div class="pub-label-row">
                        <label class="pub-label" for="remote-config" @click.prevent>{{ t("规则配置") }}</label>
                        <button
                          v-if="canInspectSelectedRemote"
                          type="button"
                          class="pub-inline-action"
                          :disabled="remoteInspectLoading"
                          :aria-busy="remoteInspectLoading"
                          @click="inspectSelectedRemote"
                        >
                          <RefreshCw v-if="remoteInspectLoading" class="pub-spin" aria-hidden="true" />
                          <ScanSearch v-else aria-hidden="true" />
                          <span>{{ t("检验此规则") }}</span>
                        </button>
                      </div>
                      <div
                        class="pub-select-host"
                        @click.capture="handleRemoteSelectClick"
                        @pointerdown.capture="handleRemoteSelectPointerDown"
                      >
                        <el-select
                          id="remote-config"
                          ref="remoteSelectRef"
                          v-model="remoteConfigValue"
                          class="pub-select"
                          fit-input-width
                          filterable
                          allow-create
                          default-first-option
                          :offset="POPUP_OFFSET"
                          popper-class="pub-select-popper pub-select-popper--remote"
                          :class="{ 'is-invalid': errors.remoteConfig, 'is-open': remoteMenuOpen }"
                          :aria-invalid="Boolean(errors.remoteConfig)"
                          :placeholder="t('选择或输入规则地址')"
                          @visible-change="remoteMenuOpen = $event"
                          @change="blurSelectAfterPick(remoteSelectRef)"
                        >
                          <template #label="{ label, value }">
                            <span class="pub-remote-selected">
                              <span class="pub-remote-selected__label">{{ label }}</span>
                              <span v-if="remoteTagsForValue(value).length" class="pub-remote-tags">
                                <span
                                  v-for="(tag, tagIndex) in remoteTagsForValue(value)"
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
                            v-if="remoteConfigCustom"
                            :label="remoteConfigCustom"
                            :value="remoteConfigCustom"
                          />
                          <el-option-group
                            v-for="(group, groupIndex) in remoteConfigGroups"
                            :key="`${groupIndex}-${group.label}`"
                            :label="group.label"
                          >
                            <el-option
                              v-for="(item, optionIndex) in group.options"
                              :key="`${optionIndex}-${item.value}`"
                              :label="item.label"
                              :value="item.value"
                            >
                              <span class="pub-remote-option">
                                <span class="pub-remote-option__label">{{ item.label }}</span>
                                <span v-if="item.tags?.length" class="pub-remote-tags">
                                  <span
                                    v-for="(tag, tagIndex) in item.tags"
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
                    </div>
                  </div>

                  <div class="pub-advanced-wrap">
                    <el-button
                      text
                      native-type="button"
                      class="pub-adv-toggle"
                      :aria-expanded="advancedOpen"
                      aria-controls="advanced-panel"
                      @click="advancedOpen = !advancedOpen"
                    >
                      <span class="pub-adv-toggle__icon" aria-hidden="true">
                        <SlidersHorizontal />
                      </span>
                      <span class="pub-adv-toggle__copy">
                        <strong class="pub-adv-toggle__title">{{ t("高级设置") }}</strong>
                        <small>{{ t("筛选节点、调整连接参数与客户端兼容选项") }}</small>
                      </span>
                      <span class="pub-adv-toggle__action">
                        <span v-if="advancedActiveCount > 0" class="pub-adv-toggle__badge">
                          {{ t("已调整 {count} 项", { count: advancedActiveCount }) }}
                        </span>
                        <span class="pub-adv-toggle__label">{{ advancedOpen ? t("收起") : t("展开") }}</span>
                        <ChevronDown
                          class="pub-adv-toggle__chevron"
                          :class="{ 'is-open': advancedOpen }"
                          aria-hidden="true"
                        />
                      </span>
                    </el-button>

                    <div
                      class="pub-adv-reveal"
                      :class="{ 'is-open': advancedOpen }"
                      :inert="!advancedOpen"
                      :aria-hidden="!advancedOpen"
                    >
                      <div id="advanced-panel" class="pub-adv-panel">
                        <div class="pub-adv-groups">
                          <section class="pub-adv-group" aria-labelledby="adv-group-nodes">
                            <header class="pub-adv-group__head">
                              <h2 id="adv-group-nodes">{{ t("节点与命名") }}</h2>
                              <p>{{ t("筛选或重命名节点，留空保持原样") }}</p>
                            </header>
                            <div class="pub-adv-fields">
                              <div class="pub-field pub-field--compact">
                                <div class="pub-field-label-row">
                                  <label for="include-remarks">{{ t("包含节点") }}</label>
                                  <PubHelp
                                    :title="t('包含节点')"
                                    :desc="t('只保留名称匹配的节点，支持正则表达式；多个关键词用 | 分隔，留空则不过滤。')"
                                    :example="t('香港|日本')"
                                  />
                                </div>
                                <PubTextarea
                                  id="include-remarks"
                                  v-model="form.includeRemarks"
                                  :rows="1"
                                  class="pub-resizable-line"
                                  :placeholder="t('如 香港|日本')"
                                  autocomplete="off"
                                  spellcheck="false"
                                  @keydown.enter.prevent
                                />
                              </div>
                              <div class="pub-field pub-field--compact">
                                <div class="pub-field-label-row">
                                  <label for="exclude-remarks">{{ t("排除节点") }}</label>
                                  <PubHelp
                                    :title="t('排除节点')"
                                    :desc="t('排除名称匹配的节点，支持正则表达式；多个关键词用 | 分隔，留空则不排除。')"
                                    :example="t('过期|剩余流量|官网')"
                                  />
                                </div>
                                <PubTextarea
                                  id="exclude-remarks"
                                  v-model="form.excludeRemarks"
                                  :rows="1"
                                  class="pub-resizable-line"
                                  :placeholder="t('如 过期|官网')"
                                  autocomplete="off"
                                  spellcheck="false"
                                  @keydown.enter.prevent
                                />
                              </div>
                              <div class="pub-field pub-field--compact">
                                <div class="pub-field-label-row">
                                  <label for="rename">{{ t("节点命名") }}</label>
                                  <PubHelp
                                    :title="t('节点命名')"
                                    :desc="t('按「原名称@新名称」重命名节点，多条规则用反引号 ` 分隔，留空则保持原名。')"
                                    :example="t('香港@香港01`日本@JP')"
                                  />
                                </div>
                                <PubTextarea
                                  id="rename"
                                  v-model="form.rename"
                                  :rows="1"
                                  class="pub-resizable-line"
                                  :placeholder="t('如 香港@香港01')"
                                  autocomplete="off"
                                  spellcheck="false"
                                  @keydown.enter.prevent
                                />
                              </div>
                              <div class="pub-field pub-field--compact">
                                <div class="pub-field-label-row">
                                  <label for="filename">{{ t("订阅命名") }}</label>
                                  <PubHelp
                                    :title="t('订阅命名')"
                                    :desc="t('自定义导出的订阅文件名，只填名称、不要带路径；留空使用默认文件名。')"
                                    example="my-sub"
                                  />
                                </div>
                                <PubTextarea
                                  id="filename"
                                  v-model="form.filename"
                                  :rows="1"
                                  class="pub-resizable-line"
                                  :placeholder="t('如 my-sub')"
                                  autocomplete="off"
                                  spellcheck="false"
                                  @keydown.enter.prevent
                                />
                              </div>
                            </div>
                            <div class="pub-option-grid">
                              <div class="pub-option">
                                <el-checkbox v-model="form.nodeList" class="pub-check">{{ t("仅输出节点信息") }}</el-checkbox>
                                <PubHelp
                                  :title="t('仅输出节点信息')"
                                  :desc="t('只生成节点列表，不包含策略组和分流规则，适合把节点导入其他客户端或测速。')"
                                  :example="t('生成 Clash 节点列表 / 节点 JSON')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.insert" class="pub-check">{{ t("插入默认节点") }}</el-checkbox>
                                <PubHelp
                                  :title="t('插入默认节点')"
                                  :desc="t('在订阅开头加入服务端预设的提示节点（如官网地址、剩余流量），需要保留这些提示时开启。')"
                                  :example="t('保留剩余流量、到期时间提示节点')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.sort" class="pub-check">{{ t("基础节点排序") }}</el-checkbox>
                                <PubHelp
                                  :title="t('基础节点排序')"
                                  :desc="t('按名称重新排序节点或策略组，方便按地区、字母顺序查找。')"
                                  :example="t('节点按字母或地区顺序排列')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.fdn" class="pub-check">{{ t("过滤不支持节点") }}</el-checkbox>
                                <PubHelp
                                  :title="t('过滤不支持节点')"
                                  :desc="t('剔除当前客户端不支持的节点，避免导入后因为节点不兼容而报错。')"
                                  :example="t('Surge 转换时剔除不支持的协议节点')"
                                />
                              </div>
                            </div>
                          </section>

                          <section class="pub-adv-group" aria-labelledby="adv-group-connection">
                            <header class="pub-adv-group__head">
                              <h2 id="adv-group-connection">{{ t("连接与订阅") }}</h2>
                              <p>{{ t("协议开关、更新间隔与设备信息") }}</p>
                            </header>
                            <div class="pub-option-grid">
                              <div class="pub-option">
                                <el-checkbox v-model="form.udp" class="pub-check">{{ t("启用 UDP") }}</el-checkbox>
                                <PubHelp
                                  :title="t('启用 UDP')"
                                  :desc="t('允许节点转发 UDP 流量，游戏、语音通话等场景通常需要开启。')"
                                  :example="t('香港节点开启 UDP 用于游戏')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.xudp" class="pub-check">{{ t("启用 XUDP") }}</el-checkbox>
                                <PubHelp
                                  :title="t('启用 XUDP')"
                                  :desc="t('为 VLESS / VMess 等节点启用 XUDP 复用，UDP 直连失败或丢包时可以开启试试。')"
                                  :example="t('VLESS 节点 UDP 游戏 / 语音')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.tfo" class="pub-check">{{ t("启用 TFO") }}</el-checkbox>
                                <PubHelp
                                  :title="t('启用 TFO')"
                                  :desc="t('开启 TCP Fast Open 来缩短连接建立时间，需要服务端和网络同时支持。')"
                                  :example="t('服务端支持 TFO 时勾选')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.tls13" class="pub-check">{{ t("开启 TLS 1.3") }}</el-checkbox>
                                <PubHelp
                                  :title="t('开启 TLS 1.3')"
                                  :desc="t('为支持 TLS 1.3 的节点启用 TLS 1.3，客户端和服务端都支持时再打开。')"
                                  :example="t('节点支持 TLS 1.3 时勾选')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.scv" class="pub-check">{{ t("跳过证书验证") }}</el-checkbox>
                                <PubHelp
                                  :title="t('跳过证书验证')"
                                  :desc="t('忽略 TLS 证书校验，仅用于自签名证书导致无法连接的节点；会降低连接安全性。')"
                                  :example="t('自签名证书节点连接失败时尝试')"
                                />
                              </div>
                            </div>
                            <div class="pub-adv-fields">
                              <div class="pub-field pub-field--compact">
                                <div class="pub-field-label-row">
                                  <label for="interval">{{ t("更新间隔") }} <span class="pub-label-hint">{{ t("（天）") }}</span></label>
                                  <PubHelp
                                    :title="t('更新间隔（天）')"
                                    :desc="t('订阅的自动更新间隔天数，留空则不写入；范围 1–3650 天。')"
                                    :example="t('1（每天更新）')"
                                  />
                                </div>
                                <PubTextarea
                                  id="interval"
                                  v-model="form.interval"
                                  :rows="1"
                                  class="pub-resizable-line"
                                  inputmode="numeric"
                                  :class="{ 'is-invalid': errors.interval }"
                                  :aria-invalid="Boolean(errors.interval)"
                                  :placeholder="t('如 1 或 7')"
                                  autocomplete="off"
                                  spellcheck="false"
                                  @keydown.enter.prevent
                                />
                                <el-text v-if="errors.interval" type="danger" size="small" class="pub-error">
                                  {{ errors.interval }}
                                </el-text>
                              </div>
                              <div class="pub-field pub-field--compact">
                                <div class="pub-field-label-row">
                                  <label for="devid">{{ t("远程设备") }}</label>
                                  <PubHelp
                                    :title="t('远程设备')"
                                    :desc="t('仅 Quantumult X 远程资源需要填写设备 ID，其他客户端留空即可。')"
                                    example="A1B2C3D4E5F6"
                                  />
                                </div>
                                <PubTextarea
                                  id="devid"
                                  v-model="form.devid"
                                  :rows="1"
                                  class="pub-resizable-line"
                                  :placeholder="t('如 A1B2C3D4E5F6')"
                                  autocomplete="off"
                                  spellcheck="false"
                                  @keydown.enter.prevent
                                />
                              </div>
                            </div>
                          </section>

                          <section class="pub-adv-group" aria-labelledby="adv-group-client">
                            <header class="pub-adv-group__head">
                              <h2 id="adv-group-client">{{ t("客户端兼容") }}</h2>
                              <p>{{ t("按使用的客户端选择兼容选项") }}</p>
                            </header>
                            <div class="pub-option-grid pub-option-grid--client">
                              <div class="pub-option">
                                <el-checkbox v-model="form.emoji" class="pub-check">Emoji</el-checkbox>
                                <PubHelp
                                  title="Emoji"
                                  :desc="t('在节点名称前加上地区或国旗 Emoji，方便在客户端里快速辨认地区。')"
                                  :example="t('香港节点显示为 🇭🇰 香港')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.expand" class="pub-check">{{ t("展开规则全文") }}</el-checkbox>
                                <PubHelp
                                  :title="t('展开规则全文')"
                                  :desc="t('把远程规则集展开成完整规则写入订阅；配置太大或客户端支持 rule-provider 时可以关闭。')"
                                  :example="t('Clash 使用 rule-provider 时可关闭')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.appendType" class="pub-check">{{ t("插入节点类型") }}</el-checkbox>
                                <PubHelp
                                  :title="t('插入节点类型')"
                                  :desc="t('在节点名称后加上协议标记，方便在客户端里区分不同协议的节点。')"
                                  :example="t('香港节点显示为 香港 [SS]')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.newName" class="pub-check">{{ t("Clash 新字段名") }}</el-checkbox>
                                <PubHelp
                                  :title="t('Clash 新字段名')"
                                  :desc="t('使用新版 Clash 字段名（proxies、proxy-groups、rules）。Mihomo、Clash Verge Rev、Stash 等新客户端保持开启，旧客户端不兼容时再关闭。')"
                                  :example="t('Mihomo / Clash Verge Rev / Stash 保持开启')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.clashDoh" class="pub-check">Clash.DoH</el-checkbox>
                                <PubHelp
                                  title="Clash.DoH"
                                  :desc="t('为 Clash 配置写入 DoH DNS 设置，仅在目标为 Clash 且客户端支持 DoH 时需要开启。')"
                                  :example="t('Clash 启用 DoH 解析时勾选')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.surgeDoh" class="pub-check">Surge.DoH</el-checkbox>
                                <PubHelp
                                  title="Surge.DoH"
                                  :desc="t('为 Surge 配置写入 DoH DNS 设置，仅在目标为 Surge 时生效。')"
                                  :example="t('Surge 配置使用 DoH 时勾选')"
                                />
                              </div>
                              <div class="pub-option">
                                <el-checkbox v-model="form.singboxIpv6" class="pub-check">Sing-Box IPv6</el-checkbox>
                                <PubHelp
                                  title="Sing-Box IPv6"
                                  :desc="t('允许 Sing-Box 通过 IPv6 解析并连接节点，仅在目标为 Sing-Box 且节点支持 IPv6 时开启。')"
                                  :example="t('Sing-Box 节点含 IPv6 地址时勾选')"
                                />
                              </div>
                            </div>
                          </section>
                        </div>
                      </div>
                    </div>
                  </div>

                  <el-alert
                    v-if="serviceNotice"
                    class="pub-note"
                    type="warning"
                    :closable="false"
                    show-icon
                    :title="serviceNotice"
                  />
                  <el-text v-if="shortError" type="danger" size="small" class="pub-error">
                    {{ shortError }}
                  </el-text>
                </div>

                <footer class="pub-sheet-foot">
                  <p class="pub-sheet-foot__hint">
                    <ShieldCheck aria-hidden="true" />
                    <span v-if="shortLinkAvailable">
                      {{ t("短链隐藏原始地址 · 默认 {days} 天", { days: config.shortLink.defaultTtlDays }) }}
                      · {{ shortRenewalHint }}
                    </span>
                    <span v-else>
                      {{ t("转换参数仅用于生成订阅地址，短链不会反向暴露原始链接") }}
                    </span>
                  </p>
                  <div class="pub-sheet-foot__btns">
                    <el-button
                      native-type="button"
                      class="pub-main-btn pub-main-btn--secondary"
                      :icon="Link2"
                      :disabled="!config.convertEnabled"
                      :title="convertBlockedReason || undefined"
                      @click="generateLong"
                    >
                      {{ t("生成订阅链接") }}
                    </el-button>
                    <el-button
                      type="primary"
                      native-type="submit"
                      class="pub-main-btn pub-main-btn--primary"
                      :icon="Scissors"
                      :loading="creatingShort"
                      :disabled="!shortLinkAvailable"
                      :title="shortLinkBlockedReason || undefined"
                    >
                      {{ creatingShort ? t("生成中…") : t("生成短链") }}
                    </el-button>
                  </div>
                </footer>
              </form>
            </el-card>

            <Transition name="pub-result-fade">
              <section
                v-if="outputReady"
                ref="resultCardRef"
                class="pub-result-wrap"
                :aria-label="t('转换结果')"
              >
                <el-card shadow="never" class="pub-card pub-result-card pub-output is-ready">
                  <div class="pub-result-head">
                    <div class="pub-result-title-wrap">
                      <h2>{{ t("转换结果") }}</h2>
                    </div>
                    <span class="pub-result-state is-ready">
                      <span class="pub-result-state__dot" aria-hidden="true" />
                      {{ t("已生成") }}
                    </span>
                  </div>

                  <div class="pub-output__grid">
                    <div v-if="shortUrl" class="pub-output__item is-active">
                      <div class="pub-output__head">
                        <label class="pub-output__label" for="custom-short-url">
                          {{ t("订阅短链") }}
                          <span class="pub-recommend-badge">{{ t("推荐") }}</span>
                        </label>
                        <span class="pub-output__note">{{ t("隐藏原始订阅链接") }}</span>
                      </div>
                      <div class="pub-output__control">
                        <output
                          id="custom-short-url"
                          class="pub-output__value"
                          :aria-label="t('订阅短链')"
                          spellcheck="false"
                        >{{ shortUrl }}</output>
                        <el-button
                          class="pub-copy-btn"
                          :class="{ 'is-copied': isCopied('short') }"
                          :icon="isCopied('short') ? Check : Copy"
                          :aria-label="isCopied('short') ? t('已复制订阅短链') : t('复制订阅短链')"
                          @click="copyText(shortUrl, t('订阅短链'), 'short')"
                        >
                          {{ isCopied("short") ? t("已复制") : t("复制短链") }}
                        </el-button>
                      </div>
                      <el-text
                        v-if="shortExpiresAt"
                        type="info"
                        size="small"
                        class="pub-output__meta"
                      >
                        {{ t("{time} 到期", { time: formatDateTime(shortExpiresAt) }) }} · {{ shortRenewalHint }}
                      </el-text>
                      <el-text v-if="shortStale" type="warning" size="small" class="pub-warn">
                        {{ t("参数已修改，短链仍对应上次生成的内容。") }}
                      </el-text>
                    </div>

                    <div v-if="longUrl" class="pub-output__item is-active">
                      <div class="pub-output__head">
                        <label class="pub-output__label" for="custom-sub-url">{{ t("订阅链接") }}</label>
                        <span class="pub-output__note">{{ t("完整参数链接") }}</span>
                      </div>
                      <div class="pub-output__control">
                        <output
                          id="custom-sub-url"
                          class="pub-output__value"
                          :aria-label="t('订阅链接')"
                          spellcheck="false"
                        >{{ longUrl }}</output>
                        <el-button
                          class="pub-copy-btn"
                          :class="{ 'is-copied': isCopied('long') }"
                          :icon="isCopied('long') ? Check : Copy"
                          :aria-label="isCopied('long') ? t('已复制订阅链接') : t('复制订阅链接')"
                          @click="copyText(longUrl, t('订阅链接'), 'long')"
                        >
                          {{ isCopied("long") ? t("已复制") : t("复制链接") }}
                        </el-button>
                      </div>
                      <el-text v-if="longStale" type="warning" size="small" class="pub-warn">
                        {{ t("参数已修改，请重新生成。") }}
                      </el-text>
                    </div>

                    <div v-if="quickImportItems.length > 0" class="pub-quick-import">
                      <div class="pub-quick-import__main">
                        <div class="pub-quick-import__head">
                          <span class="pub-quick-import__title">
                            <Smartphone class="pub-quick-import__icon" aria-hidden="true" />
                            <span>{{ t("一键导入客户端") }}</span>
                          </span>
                          <span class="pub-quick-import__source" :class="{ 'is-short': Boolean(shortUrl) }">
                            {{ shortUrl ? t("基于短链") : t("基于完整链接") }}
                          </span>
                        </div>
                        <div class="pub-quick-import__grid">
                          <a
                            v-for="item in quickImportItems"
                            :key="item.key"
                            :href="item.href"
                            :target="item.external ? '_blank' : undefined"
                            :rel="item.external ? 'noopener noreferrer' : undefined"
                            class="pub-import-btn"
                            :class="{ 'is-matched': item.matched }"
                            @click="handleQuickImportClick($event, item)"
                          >
                            <ExternalLink class="pub-import-btn__icon" aria-hidden="true" />
                            <span>{{ item.label }}</span>
                          </a>
                        </div>
                        <div v-if="importFallbackClient" class="pub-import-fallback" role="alert">
                          <TriangleAlert class="pub-import-fallback__icon" aria-hidden="true" />
                          <div class="pub-import-fallback__content">
                            <p class="pub-import-fallback__text">
                              {{
                                t(
                                  "未能唤起 {client}，可能未安装客户端、未关联协议，或在内置浏览器中被拦截。可复制链接手动导入或使用二维码扫码。",
                                  { client: importFallbackClient },
                                )
                              }}
                            </p>
                            <div class="pub-import-fallback__actions">
                              <button
                                type="button"
                                class="pub-import-fallback__copy"
                                @click="
                                  copyText(
                                    activeImportUrl,
                                    shortUrl ? t('订阅短链') : t('订阅链接'),
                                    'import-fallback',
                                  )
                                "
                              >
                                <Check v-if="isCopied('import-fallback')" aria-hidden="true" />
                                <Copy v-else aria-hidden="true" />
                                <span>{{ isCopied("import-fallback") ? t("已复制") : t("复制链接") }}</span>
                              </button>
                            </div>
                          </div>
                          <button
                            type="button"
                            class="pub-import-fallback__close"
                            :aria-label="t('关闭提示')"
                            @click="clearImportFallback"
                          >
                            <X aria-hidden="true" />
                          </button>
                        </div>
                        <p class="pub-quick-import__hint">
                          {{
                            shortUrl
                              ? t("二维码与一键导入均使用短链，避免暴露原始订阅地址。")
                              : shortLinkAvailable
                                ? t("点击按钮唤起本地客户端导入；如需隐藏原地址，可先转为短链。")
                                : t("点击按钮唤起本地客户端导入。")
                          }}
                        </p>
                      </div>

                      <div class="pub-quick-import__qr">
                        <template v-if="qrData">
                          <div class="pub-qr-frame">
                            <svg
                              :viewBox="`0 0 ${qrData.size} ${qrData.size}`"
                              class="pub-qr-svg"
                              shape-rendering="crispEdges"
                              role="img"
                              :aria-label="t('订阅链接二维码')"
                            >
                              <rect width="100%" height="100%" fill="#ffffff" />
                              <path :d="qrData.path" fill="#0b1220" />
                            </svg>
                          </div>
                          <span class="pub-quick-import__qr-caption">{{ t("扫码订阅") }}</span>
                        </template>
                        <div v-else class="pub-qr-fallback">
                          <QrCode class="pub-qr-fallback__icon" aria-hidden="true" />
                          <span class="pub-qr-fallback__text">{{ t("链接较长，转为短链后可扫码") }}</span>
                          <button
                            v-if="shortLinkAvailable && !creatingShort"
                            type="button"
                            class="pub-inline-action"
                            @click="generateShort"
                          >
                            <Scissors aria-hidden="true" />
                            <span>{{ t("转为短链") }}</span>
                          </button>
                        </div>
                      </div>
                    </div>

                    <div v-if="longUrl && !shortUrl && shortLinkAvailable && !creatingShort && Boolean(qrData)" class="pub-output__alt">
                      <span>{{ t("想隐藏原始订阅链接？") }}</span>
                      <button
                        type="button"
                        class="pub-inline-action"
                        :disabled="creatingShort"
                        @click="generateShort"
                      >
                        <Scissors aria-hidden="true" />
                        <span>{{ creatingShort ? t("生成中…") : t("转为短链") }}</span>
                      </button>
                    </div>
                  </div>
                </el-card>
              </section>
            </Transition>
          </main>

          <section
            v-else
            key="inspect"
            id="pub-panel-inspect"
            class="pub-workbench"
            role="tabpanel"
            aria-labelledby="pub-tab-inspect"
          >
            <RuleInspectSection
              v-model:selected-key="lastInspectKey"
              v-model:last-report="lastInspectReport"
              @notify="notify"
            />
          </section>
        </TabPanelTransition>
      </div>

      <footer class="pub-footer" :aria-label="t('站点信息')">
        <span v-if="versionProvider" class="pub-footer__copyright">© {{ currentYear }} {{ versionProvider }}</span>
        <span v-if="versionProvider && serviceVersion" class="pub-footer__sep" aria-hidden="true">·</span>
        <span v-if="serviceVersion" class="pub-footer__version">{{ serviceVersion }}</span>
        <span v-if="versionProvider || serviceVersion" class="pub-footer__sep" aria-hidden="true">·</span>
        <button
          type="button"
          class="pub-footer__safety"
          aria-haspopup="dialog"
          @click="safetyNoticeOpen = true"
        >
          <ShieldAlert aria-hidden="true" />
          <span>{{ t("安全与使用须知") }}</span>
        </button>
      </footer>
    </div>

    <el-dialog
      v-model="parseOpen"
      class="pub-dialog"
      width="560px"
      align-center
      :title="t('解析链接')"
    >
      <p class="pub-dialog-desc">
        {{ t("粘贴完整的订阅转换长链接，自动把参数填回表单。") }}
      </p>
      <label class="pub-field-label" for="parse-input">{{ t("长链接") }}</label>
      <PubTextarea
        id="parse-input"
        v-model="parseInput"
        :rows="7"
        class="pub-mono"
        placeholder="https://sub.example.com/sub?target=clash&url=..."
        spellcheck="false"
        autocomplete="off"
      />
      <el-text v-if="parseError" type="danger" size="small" class="pub-error" role="alert">
        {{ parseError }}
      </el-text>
      <el-text type="info" size="small" class="pub-hint">
        {{ t("不支持解析") }} <code>/d/&lt;code&gt;</code> {{ t("短链，以免暴露原始订阅链接。") }}
      </el-text>
      <template #footer>
        <el-button @click="closeParse()">{{ t("取消") }}</el-button>
        <el-button
          type="primary"
          :icon="ClipboardPaste"
          :disabled="!parseInput.trim()"
          @click="confirmParse"
        >
          {{ t("解析并填入") }}
        </el-button>
      </template>
    </el-dialog>

    <el-dialog
      v-model="safetyNoticeOpen"
      class="pub-dialog pub-safety-dialog"
      width="480px"
      align-center
      :title="t('安全与使用须知')"
    >
      <div class="pub-safety-hero" role="note">
        <span class="pub-safety-hero__badge" aria-hidden="true">
          <ShieldAlert />
        </span>
        <div class="pub-safety-hero__copy">
          <p class="pub-safety-hero__title">
            {{ t("在线转换涉及订阅链路转发，请务必知悉风险") }}
          </p>
          <p class="pub-safety-hero__sub">
            {{ t("无论服务是否完成认证，使用前均建议确认站点可信度。") }}
          </p>
        </div>
      </div>

      <ul class="pub-safety-list">
        <li class="pub-safety-item">
          <span class="pub-safety-item__icon is-info" aria-hidden="true">
            <Server />
          </span>
          <div class="pub-safety-item__body">
            <p class="pub-safety-item__title">{{ t("链路经由服务端处理") }}</p>
            <p class="pub-safety-item__desc">
              {{ t("订阅链接与节点配置会经由当前服务及上游转换后端处理，服务端具备接触或记录请求链接的能力，存在泄露风险。") }}
            </p>
          </div>
        </li>
        <li class="pub-safety-item">
          <span class="pub-safety-item__icon is-warn" aria-hidden="true">
            <ShieldAlert />
          </span>
          <div class="pub-safety-item__body">
            <p class="pub-safety-item__title">{{ t("请仅使用可信服务") }}</p>
            <p class="pub-safety-item__desc">
              {{ t("请仅在完全信任的服务或自建实例上使用；切勿将敏感或高价值订阅链接提交至不明来源的公开转换站。") }}
            </p>
          </div>
        </li>
        <li class="pub-safety-item">
          <span class="pub-safety-item__icon is-ok" aria-hidden="true">
            <ShieldCheck />
          </span>
          <div class="pub-safety-item__body">
            <p class="pub-safety-item__title">{{ t("降低暴露建议") }}</p>
            <p class="pub-safety-item__desc">
              {{ t("对外分享时优先使用短链隐藏原始链接；对隐私要求较高的场景，推荐自行部署 Subgate 实例。") }}
            </p>
          </div>
        </li>
      </ul>

      <template #footer>
        <el-button type="primary" class="pub-safety-confirm" @click="safetyNoticeOpen = false">
          {{ t("我已了解") }}
        </el-button>
      </template>
    </el-dialog>

    <RuleInspectReportDialog
      v-if="remoteInspectMounted"
      v-model:open="remoteInspectOpen"
      :report="remoteInspectReport"
      variant="public"
    />
  </div>
</template>
