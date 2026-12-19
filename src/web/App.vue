<script setup lang="ts">
import type { BackendStatus, BlacklistInput, BlacklistType, DashboardStats } from "@shared/types";
import {
  AlertCircle,
  CheckCircle2,
  LayoutDashboard,
  LogOut,
  Moon,
  ScrollText,
  Settings,
  ShieldBan,
  ShieldCheck,
  Sun,
} from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { api, ApiError } from "./api";
import BlacklistView from "./components/BlacklistView.vue";
import LoginView from "./components/LoginView.vue";
import LogsView from "./components/LogsView.vue";
import OverviewView from "./components/OverviewView.vue";
import QuickBanModal from "./components/QuickBanModal.vue";
import SettingsView from "./components/SettingsView.vue";

type TabKey = "overview" | "logs" | "blacklist" | "settings";
type AccentKey = "lime" | "blue" | "iris";

const ACCENTS: Array<{ key: AccentKey; label: string }> = [
  { key: "lime", label: "青柠" },
  { key: "blue", label: "天际蓝" },
  { key: "iris", label: "鸢尾紫" },
];

const NAV_ITEMS: Array<{
  key: TabKey;
  label: string;
  icon: typeof LayoutDashboard;
}> = [
  { key: "overview", label: "概览", icon: LayoutDashboard },
  { key: "logs", label: "请求日志", icon: ScrollText },
  { key: "blacklist", label: "黑名单", icon: ShieldBan },
  { key: "settings", label: "设置", icon: Settings },
];

const activeTab = ref<TabKey>("overview");
const checkingAuth = ref(true);
const authenticated = ref(false);
const authRequired = ref(false);

const stats = ref<DashboardStats | null>(null);
const backend = ref<BackendStatus | null>(null);
const loadingOverview = ref(false);

const logPreset = ref<{ ip?: string; domain?: string; subId?: string; target?: string } | null>(null);
const blacklistRef = ref<InstanceType<typeof BlacklistView> | null>(null);

const banModal = ref<{
  open: boolean;
  type: BlacklistType;
  pattern: string;
  reason: string;
}>({
  open: false,
  type: "ip",
  pattern: "",
  reason: "",
});
const banSubmitting = ref(false);

const toast = ref<{ message: string; tone: "ok" | "err" } | null>(null);
let toastTimer: ReturnType<typeof setTimeout> | null = null;

const isDark = ref(true);
const accent = ref<AccentKey>("lime");

const currentNav = computed(
  () =>
    NAV_ITEMS.find((item) => item.key === activeTab.value) ?? {
      key: "overview",
      label: "概览",
      icon: LayoutDashboard,
    },
);

const backendPill = computed(() => {
  if (!backend.value) return { label: "检测中", dotClass: "bg-ink-3" };
  if (backend.value.online) return { label: "后端在线", dotClass: "bg-ok st-dot--pulse" };
  return { label: "后端离线", dotClass: "bg-danger" };
});

function applyTheme(dark: boolean) {
  isDark.value = dark;
  document.documentElement.classList.toggle("dark", dark);
  localStorage.setItem("sg_theme", dark ? "dark" : "light");
}

function applyAccent(next: AccentKey) {
  accent.value = next;
  document.documentElement.dataset.accent = next;
  localStorage.setItem("sg_accent", next);
}

function accentColor(key: AccentKey): string {
  if (isDark.value) {
    return { lime: "#c9f24a", blue: "#36b9ff", iris: "#b8a2ef" }[key];
  }
  return { lime: "#c9f24a", blue: "#0961e8", iris: "#6d51b3" }[key];
}

function initPreferences() {
  const savedTheme = localStorage.getItem("sg_theme");
  applyTheme(savedTheme ? savedTheme === "dark" : true);
  const savedAccent = localStorage.getItem("sg_accent");
  applyAccent(savedAccent === "blue" || savedAccent === "iris" ? savedAccent : "lime");
}

function notify(message: string, tone: "ok" | "err" = "ok") {
  toast.value = { message, tone };
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toast.value = null;
  }, 3200);
}

async function refreshOverview() {
  loadingOverview.value = true;
  try {
    const [s, b] = await Promise.all([api.stats(24), api.backendStatus()]);
    stats.value = s;
    backend.value = b;
  } catch (err) {
    if (err instanceof ApiError && err.status === 401) {
      authenticated.value = false;
      return;
    }
    notify(`加载概览失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    loadingOverview.value = false;
  }
}

async function checkAuth() {
  checkingAuth.value = true;
  try {
    const state = await api.me();
    authenticated.value = state.authenticated;
    authRequired.value = state.authRequired;
    if (state.authenticated) {
      await refreshOverview();
    }
  } catch {
    authenticated.value = false;
  } finally {
    checkingAuth.value = false;
  }
}

async function handleAuthenticated() {
  authenticated.value = true;
  authRequired.value = true;
  await refreshOverview();
}

async function handleLogout() {
  await api.logout().catch(() => {});
  authenticated.value = false;
  activeTab.value = "overview";
}

function openQuickBan(payload: { type: BlacklistType; pattern: string; reason: string }) {
  banModal.value = {
    open: true,
    type: payload.type,
    pattern: payload.pattern,
    reason: payload.reason,
  };
}

function openAddRule(type: BlacklistType = "ip") {
  banModal.value = {
    open: true,
    type,
    pattern: "",
    reason: "",
  };
}

async function submitBan(payload: BlacklistInput) {
  banSubmitting.value = true;
  try {
    await api.addBlacklist(payload);
    banModal.value.open = false;
    notify(`已加入黑名单：${payload.pattern}`, "ok");
    refreshOverview();
    blacklistRef.value?.reload();
  } catch (err) {
    notify(`添加黑名单失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    banSubmitting.value = false;
  }
}

function jumpToLogs(filter: { ip?: string; domain?: string; subId?: string; target?: string }) {
  logPreset.value = filter;
  activeTab.value = "logs";
}

initPreferences();

onMounted(() => {
  checkAuth();
});
</script>

<template>
  <div v-if="checkingAuth" class="st-root flex min-h-screen items-center justify-center">
    <div class="relative z-10 flex flex-col items-center gap-3.5">
      <div
        class="flex h-12 w-12 items-center justify-center rounded-[16px] bg-brand text-brand-ink shadow-st-2"
      >
        <ShieldCheck class="h-6 w-6" />
      </div>
      <div class="flex items-center gap-2 text-xs text-ink-3">
        <span class="st-spinner" />
        正在连接控制台...
      </div>
    </div>
  </div>

  <LoginView
    v-else-if="!authenticated"
    :is-dark="isDark"
    @toggle-theme="applyTheme(!isDark)"
    @authenticated="handleAuthenticated"
  />

  <div v-else class="st-root flex min-h-screen">
    <!-- Desktop sidebar -->
    <aside
      class="st-sidebar relative z-20 hidden h-screen w-[248px] shrink-0 flex-col lg:sticky lg:top-0 lg:flex lg:h-dvh"
    >
      <div class="flex items-center gap-3 px-5 pt-5 pb-4">
        <div
          class="flex h-9 w-9 shrink-0 items-center justify-center rounded-[12px] bg-brand text-brand-ink shadow-st-1"
        >
          <ShieldCheck class="h-5 w-5" />
        </div>
        <div class="min-w-0 leading-tight">
          <div
            class="truncate font-display text-[0.95rem] font-semibold tracking-[-0.02em] text-ink"
          >
            Subconverter
          </div>
          <div class="mt-0.5 truncate text-[10px] font-medium tracking-[0.14em] text-ink-3 uppercase">
            Guard Console
          </div>
        </div>
      </div>

      <nav class="flex flex-1 flex-col gap-1 overflow-y-auto px-3 py-3">
        <p class="px-3 pb-1.5 text-[10px] font-medium tracking-[0.12em] text-ink-3 uppercase">
          监控台
        </p>
        <button
          v-for="item in NAV_ITEMS"
          :key="item.key"
          type="button"
          class="st-nav-item"
          :class="{ 'st-nav-item--active': activeTab === item.key }"
          @click="activeTab = item.key"
        >
          <component :is="item.icon" class="h-4 w-4 shrink-0" />
          {{ item.label }}
        </button>
      </nav>

      <div class="mt-auto space-y-3 border-t border-line px-4 py-4">
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] font-medium text-ink-3">强调色</span>
          <div class="flex items-center gap-1.5">
            <button
              v-for="item in ACCENTS"
              :key="item.key"
              type="button"
              class="h-5 w-5 rounded-full border border-black/10 transition-transform hover:scale-110"
              :class="accent === item.key ? 'ring-2 ring-ink ring-offset-2 ring-offset-surface' : ''"
              :style="{ background: accentColor(item.key) }"
              :title="item.label"
              :aria-label="`强调色：${item.label}`"
              @click="applyAccent(item.key)"
            />
          </div>
        </div>
        <div
          class="flex items-center justify-between font-mono text-[10px] tracking-[0.1em] text-ink-3 uppercase"
        >
          <span>v0.1.0</span>
          <span>Rust · SQLite</span>
        </div>
      </div>
    </aside>

    <div class="relative z-10 flex min-w-0 flex-1 flex-col">
      <!-- Topbar -->
      <header
        class="st-topbar sticky top-0 z-30 flex h-14 items-center justify-between gap-3 px-4 sm:px-6 lg:px-8"
      >
        <div class="flex min-w-0 items-center gap-2.5">
          <div
            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[10px] bg-brand text-brand-ink lg:hidden"
          >
            <ShieldCheck class="h-4 w-4" />
          </div>
          <span class="truncate font-display text-[0.92rem] font-semibold text-ink lg:hidden">
            Subconverter Guard
          </span>
          <div class="hidden items-center gap-2 text-xs lg:flex">
            <span class="text-ink-3">Console</span>
            <span class="text-ink-3">/</span>
            <span class="font-medium text-ink">{{ currentNav.label }}</span>
          </div>
        </div>

        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="st-btn st-btn--quiet st-btn--sm h-8 gap-2 px-3"
            :title="backendPill.label + ' · 查看运行概览'"
            @click="activeTab = 'overview'"
          >
            <span class="st-dot" :class="backendPill.dotClass" />
            <span class="hidden text-[0.74rem] sm:inline">{{ backendPill.label }}</span>
          </button>
          <button
            type="button"
            class="st-icon-btn"
            :title="isDark ? '切换浅色' : '切换深色'"
            :aria-label="isDark ? '切换浅色' : '切换深色'"
            @click="applyTheme(!isDark)"
          >
            <Sun v-if="isDark" class="h-4 w-4" />
            <Moon v-else class="h-4 w-4" />
          </button>
          <button
            v-if="authRequired"
            type="button"
            class="st-icon-btn"
            title="退出登录"
            aria-label="退出登录"
            @click="handleLogout"
          >
            <LogOut class="h-4 w-4" />
          </button>
        </div>
      </header>

      <!-- Content -->
      <main
        class="mx-auto w-full max-w-[1240px] flex-1 px-4 pt-5 pb-28 sm:px-6 sm:pt-6 lg:pb-12 lg:px-8"
      >
        <Transition name="st-view" mode="out-in">
          <OverviewView
            v-if="activeTab === 'overview'"
            key="overview"
            :stats="stats"
            :backend="backend"
            :loading="loadingOverview"
            @refresh="refreshOverview"
            @jump-to-logs="jumpToLogs"
            @quick-ban="openQuickBan"
            @notify="notify"
          />

          <LogsView
            v-else-if="activeTab === 'logs'"
            key="logs"
            :preset-filter="logPreset"
            @consume-preset="logPreset = null"
            @quick-ban="openQuickBan"
            @notify="notify"
          />

          <BlacklistView
            v-else-if="activeTab === 'blacklist'"
            key="blacklist"
            ref="blacklistRef"
            @open-add="openAddRule"
            @changed="refreshOverview"
            @notify="notify"
          />

          <SettingsView
            v-else-if="activeTab === 'settings'"
            key="settings"
            :backend="backend"
            @notify="notify"
          />
        </Transition>
      </main>

      <!-- Mobile tab bar -->
      <nav
        class="st-mobile-nav fixed inset-x-0 bottom-0 z-30 grid grid-cols-4 px-2 pt-1.5 pb-[max(0.45rem,env(safe-area-inset-bottom))] lg:hidden"
      >
        <button
          v-for="item in NAV_ITEMS"
          :key="item.key"
          type="button"
          class="flex flex-col items-center justify-center gap-1 rounded-xl py-1 text-[10.5px] font-medium transition-colors"
          :class="activeTab === item.key ? 'text-brand-text' : 'text-ink-3 hover:text-ink'"
          @click="activeTab = item.key"
        >
          <span
            class="flex h-7 w-12 items-center justify-center rounded-full transition-colors"
            :class="activeTab === item.key ? 'bg-brand-soft' : ''"
          >
            <component :is="item.icon" class="h-4 w-4" />
          </span>
          {{ item.label }}
        </button>
      </nav>
    </div>

    <QuickBanModal
      :open="banModal.open"
      :initial-type="banModal.type"
      :initial-pattern="banModal.pattern"
      :initial-reason="banModal.reason"
      :submitting="banSubmitting"
      @close="banModal.open = false"
      @submit="submitBan"
    />

    <!-- Toast -->
    <Transition name="st-toast">
      <div
        v-if="toast"
        class="st-card fixed right-4 bottom-24 z-[70] flex max-w-[min(360px,calc(100vw-2rem))] items-center gap-2.5 px-4 py-3 text-xs font-medium shadow-st-2 lg:bottom-6"
      >
        <CheckCircle2 v-if="toast.tone !== 'err'" class="h-4 w-4 shrink-0 text-ok" />
        <AlertCircle v-else class="h-4 w-4 shrink-0 text-danger" />
        <span class="text-ink">{{ toast.message }}</span>
      </div>
    </Transition>
  </div>
</template>
