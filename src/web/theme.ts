import { readonly, ref } from "vue";

export type ThemePreference = "system" | "light" | "dark";
export type ThemeName = "light" | "dark";

const STORAGE_KEY = "sg_theme";
const preference = ref<ThemePreference>("system");
const resolved = ref<ThemeName>("light");

export const themePreference = readonly(preference);
export const resolvedTheme = readonly(resolved);

interface ViewTransitionLike {
  finished: Promise<void>;
}

type ViewTransitionDocument = Document & {
  startViewTransition?: (callback: () => void | Promise<void>) => ViewTransitionLike;
};

let initialized = false;
let mediaQuery: MediaQueryList | null = null;
let requestedPreference: ThemePreference = "system";
let switching = false;
let pending: { preference: ThemePreference; origin?: { x: number; y: number } } | null = null;

function readStoredPreference(): ThemePreference {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    if (value === "light" || value === "dark" || value === "system") return value;
  } catch {
    // localStorage 不可用时回退到跟随系统
  }
  return "system";
}

function systemPrefersDark(): boolean {
  if (mediaQuery) return mediaQuery.matches;
  return Boolean(window.matchMedia?.("(prefers-color-scheme: dark)").matches);
}

function resolveTheme(value: ThemePreference): ThemeName {
  if (value === "system") return systemPrefersDark() ? "dark" : "light";
  return value;
}

function applyThemeClass(theme: ThemeName): void {
  resolved.value = theme;
  document.documentElement.classList.toggle("dark", theme === "dark");
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute("content", theme === "dark" ? "#0a0a0a" : "#f1f3f8");
}

function commit(pref: ThemePreference, theme: ThemeName): void {
  preference.value = pref;
  applyThemeClass(theme);
}

function prefersReducedMotion(): boolean {
  return Boolean(window.matchMedia?.("(prefers-reduced-motion: reduce)").matches);
}

function clearTransitionState(root: HTMLElement): void {
  root.removeAttribute("data-theme-updating");
  root.removeAttribute("data-theme-dir");
  root.style.removeProperty("--st-theme-x");
  root.style.removeProperty("--st-theme-y");
  root.style.removeProperty("--st-theme-r");
}

async function applyRequest(
  pref: ThemePreference,
  origin?: { x: number; y: number },
): Promise<void> {
  const theme = resolveTheme(pref);
  if (resolved.value === theme) {
    preference.value = pref;
    return;
  }
  const doc = document as ViewTransitionDocument;
  const root = document.documentElement;
  if (origin && typeof doc.startViewTransition === "function" && !prefersReducedMotion()) {
    const x = Math.max(0, Math.min(window.innerWidth, origin.x));
    const y = Math.max(0, Math.min(window.innerHeight, origin.y));
    const radius = Math.hypot(
      Math.max(x, window.innerWidth - x),
      Math.max(y, window.innerHeight - y),
    );
    root.style.setProperty("--st-theme-x", `${x}px`);
    root.style.setProperty("--st-theme-y", `${y}px`);
    root.style.setProperty("--st-theme-r", `${radius}px`);
    root.setAttribute("data-theme-updating", "");
    // 亮转暗：新主题从点击处向外展开；暗转亮：旧主题向点击处收拢，露出新主题
    root.setAttribute("data-theme-dir", theme === "dark" ? "expand" : "contract");
    try {
      const transition = doc.startViewTransition(() => {
        commit(pref, theme);
      });
      await transition.finished.catch(() => {});
    } catch {
      commit(pref, theme);
    } finally {
      clearTransitionState(root);
    }
    return;
  }
  commit(pref, theme);
}

async function flushRequests(): Promise<void> {
  switching = true;
  try {
    while (pending) {
      const request = pending;
      pending = null;
      await applyRequest(request.preference, request.origin);
    }
  } finally {
    switching = false;
  }
}

function requestSwitch(pref: ThemePreference, origin?: { x: number; y: number }): void {
  pending = { preference: pref, origin };
  if (!switching) void flushRequests();
}

export function getRequestedThemePreference(): ThemePreference {
  return requestedPreference;
}

/** 切换主题偏好；传入点击事件时按点击位置播放圆形揭示动画。 */
export function setThemePreference(next: ThemePreference, event?: MouseEvent): void {
  if (next === requestedPreference) return;
  requestedPreference = next;
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    // 内存状态仍然生效
  }
  let origin: { x: number; y: number } | undefined;
  if (event) {
    if (event.detail > 0) {
      origin = { x: event.clientX, y: event.clientY };
    } else {
      const rect = (event.currentTarget as HTMLElement | null)?.getBoundingClientRect();
      origin = rect
        ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }
        : { x: window.innerWidth / 2, y: window.innerHeight / 2 };
    }
  }
  requestSwitch(next, origin);
}

/** 在挂载应用前读取偏好并监听系统配色与跨标签页变化。 */
export function initializeTheme(): void {
  if (initialized || typeof window === "undefined") return;
  initialized = true;
  mediaQuery = window.matchMedia("(prefers-color-scheme: dark)");
  requestedPreference = readStoredPreference();
  preference.value = requestedPreference;
  applyThemeClass(resolveTheme(requestedPreference));

  const handleSystemChange = () => {
    if (preference.value !== "system") return;
    const theme = resolveTheme("system");
    if (theme !== resolved.value) applyThemeClass(theme);
  };
  const handleStorage = (event: StorageEvent) => {
    if (event.key !== STORAGE_KEY && event.key !== null) return;
    const next = readStoredPreference();
    if (next === requestedPreference) return;
    requestedPreference = next;
    requestSwitch(next);
  };

  if (typeof mediaQuery.addEventListener === "function") {
    mediaQuery.addEventListener("change", handleSystemChange);
  } else {
    mediaQuery.addListener(handleSystemChange);
  }
  window.addEventListener("storage", handleStorage);
}
