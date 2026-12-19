<script setup lang="ts">
import type { BackendStatus, BlacklistInput, BlacklistType, DashboardStats } from "@shared/types";
import {
  LayoutDashboard,
  LogOut,
  Moon,
  ScrollText,
  Settings,
  ShieldBan,
  ShieldCheck,
  Sun,
} from "lucide-vue-next";
import { onMounted, ref } from "vue";
import { api, ApiError } from "./api";
import BlacklistView from "./components/BlacklistView.vue";
import LoginView from "./components/LoginView.vue";
import LogsView from "./components/LogsView.vue";
import OverviewView from "./components/OverviewView.vue";
import QuickBanModal from "./components/QuickBanModal.vue";
import SettingsView from "./components/SettingsView.vue";

type TabKey = "overview" | "logs" | "blacklist" | "settings";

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

const toast = ref<{ message: string; tone: "ok" | "err" } | null>(null);
let toastTimer: ReturnType<typeof setTimeout> | null = null;

const isDark = ref(true);

function applyTheme(dark: boolean) {
  isDark.value = dark;
  document.documentElement.classList.toggle("dark", dark);
  localStorage.setItem("sg_theme", dark ? "dark" : "light");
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
  try {
    await api.addBlacklist(payload);
    banModal.value.open = false;
    notify(`已加入黑名单：${payload.pattern}`, "ok");
    refreshOverview();
    blacklistRef.value?.reload();
  } catch (err) {
    notify(`添加黑名单失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  }
}

function jumpToLogs(filter: { ip?: string; domain?: string; subId?: string; target?: string }) {
  logPreset.value = filter;
  activeTab.value = "logs";
}

const navItems: Array<{ key: TabKey; label: string; icon: typeof LayoutDashboard }> = [
  { key: "overview", label: "概览", icon: LayoutDashboard },
  { key: "logs", label: "请求日志", icon: ScrollText },
  { key: "blacklist", label: "黑名单", icon: ShieldBan },
  { key: "settings", label: "设置", icon: Settings },
];

onMounted(() => {
  const saved = localStorage.getItem("sg_theme");
  applyTheme(saved ? saved === "dark" : true);
  checkAuth();
});
</script>

<template>
  <div v-if="checkingAuth" class="text-dim flex min-h-screen items-center justify-center text-sm">
    正在加载...
  </div>

  <LoginView v-else-if="!authenticated" @authenticated="handleAuthenticated" />

  <div v-else class="flex min-h-screen flex-col md:flex-row">
    <!-- Sidebar -->
    <aside class="panel flex shrink-0 flex-col border-b md:w-56 md:border-r md:border-b-0">
      <div class="flex items-center justify-between px-4 py-4 md:border-b md:border-line">
        <div class="flex items-center gap-2.5">
          <div class="flex h-8 w-8 items-center justify-center rounded-lg bg-sky-500/15 text-sky-500">
            <ShieldCheck class="h-4.5 w-4.5" />
          </div>
          <div class="leading-tight">
            <div class="text-main text-sm font-semibold">Subconverter</div>
            <div class="text-dim text-[11px] font-medium">Guard Console</div>
          </div>
        </div>
        <button
          type="button"
          class="text-dim hover:text-main rounded-lg p-1.5 md:hidden"
          @click="applyTheme(!isDark)"
        >
          <Sun v-if="isDark" class="h-4 w-4" />
          <Moon v-else class="h-4 w-4" />
        </button>
      </div>

      <nav class="flex gap-1 overflow-x-auto px-3 py-2 md:flex-1 md:flex-col md:py-3">
        <button
          v-for="item in navItems"
          :key="item.key"
          type="button"
          class="flex shrink-0 items-center gap-2.5 rounded-lg px-3 py-2 text-sm font-medium transition"
          :class="
            activeTab === item.key
              ? 'bg-sky-500/12 text-sky-600 dark:text-sky-400'
              : 'text-sub hover:bg-slate-500/8 hover:text-main'
          "
          @click="activeTab = item.key"
        >
          <component :is="item.icon" class="h-4 w-4" />
          {{ item.label }}
        </button>
      </nav>

      <div class="hidden items-center justify-between border-t border-line px-3 py-3 md:flex">
        <button
          type="button"
          class="text-dim hover:text-main inline-flex items-center gap-1.5 rounded-lg px-2 py-1.5 text-xs transition"
          @click="applyTheme(!isDark)"
        >
          <Sun v-if="isDark" class="h-3.5 w-3.5" />
          <Moon v-else class="h-3.5 w-3.5" />
          {{ isDark ? "浅色" : "深色" }}
        </button>
        <button
          v-if="authRequired"
          type="button"
          class="text-dim hover:text-rose-500 inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs transition"
          @click="handleLogout"
        >
          <LogOut class="h-3.5 w-3.5" />
          退出
        </button>
      </div>
    </aside>

    <!-- Main content -->
    <main class="min-w-0 flex-1 p-4 md:p-6">
      <div class="mx-auto max-w-6xl">
        <OverviewView
          v-if="activeTab === 'overview'"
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
          :preset-filter="logPreset"
          @consume-preset="logPreset = null"
          @quick-ban="openQuickBan"
          @notify="notify"
        />

        <BlacklistView
          v-else-if="activeTab === 'blacklist'"
          ref="blacklistRef"
          @open-add="openAddRule"
          @changed="refreshOverview"
          @notify="notify"
        />

        <SettingsView
          v-else-if="activeTab === 'settings'"
          :backend="backend"
          @notify="notify"
        />
      </div>
    </main>

    <QuickBanModal
      :open="banModal.open"
      :initial-type="banModal.type"
      :initial-pattern="banModal.pattern"
      :initial-reason="banModal.reason"
      @close="banModal.open = false"
      @submit="submitBan"
    />

    <!-- Toast -->
    <div
      v-if="toast"
      class="fixed right-5 bottom-5 z-50 rounded-xl border px-4 py-2.5 text-xs font-medium shadow-xl transition"
      :class="
        toast.tone === 'err'
          ? 'border-rose-500/30 bg-rose-600 text-white'
          : 'border-emerald-500/30 bg-emerald-600 text-white'
      "
    >
      {{ toast.message }}
    </div>
  </div>
</template>
