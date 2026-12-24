import { computed, readonly, ref } from "vue";

export type Locale = "zh" | "en";
export type MessageParams = Record<string, string | number | null | undefined>;

const STORAGE_KEY = "sg_locale";
const DEFAULT_LOCALE: Locale = "zh";

const localeRef = ref<Locale>(DEFAULT_LOCALE);
const messagesRef = ref<Record<string, string>>({});
let initialized = false;

export const locale = readonly(localeRef);
export const isEnglish = computed(() => localeRef.value === "en");

export function localeTag(value: Locale = localeRef.value): string {
  return value === "en" ? "en" : "zh-CN";
}

export function localeLanguageName(value: Locale): string {
  return value === "en" ? "English" : "中文";
}

const NATIVE_LANGUAGE_NAMES: Record<Locale, string> = {
  zh: "简体中文",
  en: "English",
};

/** 语言原生名称，供语言菜单始终以该语言自身写法展示。 */
export function localeNativeName(value: Locale): string {
  return NATIVE_LANGUAGE_NAMES[value] ?? NATIVE_LANGUAGE_NAMES.zh;
}

export function acceptLanguage(value: Locale = localeRef.value): string {
  return value === "en" ? "en-US,en;q=0.9" : "zh-CN,zh;q=0.9";
}

function interpolate(template: string, params?: MessageParams): string {
  if (!params) return template;
  return template.replace(/\{([A-Za-z0-9_]+)\}/g, (match, key: string) => {
    const value = params[key];
    return value === undefined || value === null ? match : String(value);
  });
}

function selectPlural(message: string, count: number | undefined): string {
  if (count === undefined || !message.includes("|")) return message;
  const forms = message.split("|");
  const one = forms[0] ?? message;
  const other = forms[1] ?? one;
  return count === 1 ? one : other;
}

export function t(key: string, params?: MessageParams): string {
  const raw = localeRef.value === "en" ? messagesRef.value[key] ?? key : key;
  let count: number | undefined;
  if (typeof params?.count === "number") count = params.count;
  else if (typeof params?.count === "string" && params.count.trim() !== "") {
    const parsed = Number(params.count.replace(/,/g, ""));
    if (Number.isFinite(parsed)) count = parsed;
  }
  const selected = selectPlural(raw, count);
  return interpolate(selected, params);
}

export function registerMessages(messages: Record<string, string>): void {
  messagesRef.value = { ...messagesRef.value, ...messages };
}

function readStoredLocale(): Locale {
  try {
    const stored = window.localStorage.getItem(STORAGE_KEY);
    return stored === "en" ? "en" : DEFAULT_LOCALE;
  } catch {
    return DEFAULT_LOCALE;
  }
}

function applyDocumentLocale(value: Locale): void {
  if (typeof document !== "undefined") {
    document.documentElement.lang = localeTag(value);
  }
}

export function initLocale(messages: Record<string, string>): void {
  if (initialized) {
    registerMessages(messages);
    return;
  }
  initialized = true;
  registerMessages(messages);
  if (typeof window !== "undefined") {
    localeRef.value = readStoredLocale();
  }
  applyDocumentLocale(localeRef.value);
}

export function setLocale(next: Locale): void {
  const value: Locale = next === "en" ? "en" : "zh";
  if (localeRef.value === value) return;
  localeRef.value = value;
  try {
    window.localStorage.setItem(STORAGE_KEY, value);
  } catch {
    // 忽略禁用存储时的写入失败，当前会话仍然生效。
  }
  applyDocumentLocale(value);
}

export function toggleLocale(): void {
  setLocale(localeRef.value === "en" ? "zh" : "en");
}
