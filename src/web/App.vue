<script setup lang="ts">
import type { AuthState, BackendListResponse, BlacklistInput, BlacklistType, DashboardStats } from "@shared/types";
import {
  Activity,
  AlertCircle,
  Boxes,
  CheckCircle2,
  FlaskConical,
  Gauge,
  Info,
  LayoutDashboard,
  LogOut,
  Menu,
  Route,
  ScrollText,
  Server,
  Settings,
  ShieldBan,
  Wrench,
  X,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import { api } from "./api";
import { formatVersionLabel } from "./project";
import { initTableScrollMask } from "./tableScrollMask";
import BackendsView from "./components/BackendsView.vue";
import ConvertersView from "./components/ConvertersView.vue";
import BlacklistView from "./components/BlacklistView.vue";
import ConvertTestView from "./components/ConvertTestView.vue";
import LoginView from "./components/LoginView.vue";
import LogsView from "./components/LogsView.vue";
import OverviewView from "./components/OverviewView.vue";
import QuickBanModal from "./components/QuickBanModal.vue";
import SettingsView from "./components/SettingsView.vue";
import SubscriptionsView from "./components/SubscriptionsView.vue";
import SystemView from "./components/SystemView.vue";
import BrandMark from "./components/ui/BrandMark.vue";
import ConfirmDialog from "./components/ui/ConfirmDialog.vue";
import ThemeToggle from "./components/ui/ThemeToggle.vue";

type TabKey =
  | "overview"
  | "logs"
  | "blacklist"
  | "subscriptions"
  | "backends"
  | "converters"
  | "rules"
  | "simulate"
  | "convert"
  | "settings"
  | "system";

interface NavItem {
  key: TabKey;
  label: string;
  title: string;
  group: string;
  icon: typeof LayoutDashboard;
}

const NAV_ITEMS: NavItem[] = [
  { key: "overview", label: "概览", title: "运行概览", group: "监控", icon: LayoutDashboard },
  { key: "logs", label: "请求日志", title: "请求日志", group: "监控", icon: ScrollText },
  { key: "blacklist", label: "黑名单", title: "黑名单", group: "监控", icon: ShieldBan },
  { key: "subscriptions", label: "订阅", title: "订阅统计", group: "监控", icon: Gauge },
  { key: "backends", label: "后端", title: "后端", group: "节点", icon: Server },
  { key: "converters", label: "转换器", title: "转换器", group: "节点", icon: Boxes },
  { key: "rules", label: "路由规则", title: "路由规则", group: "节点", icon: Route },
  { key: "simulate", label: "路由模拟", title: "路由模拟", group: "节点", icon: Activity },
  { key: "convert", label: "转换测试", title: "转换测试", group: "节点", icon: FlaskConical },
  { key: "settings", label: "设置", title: "设置", group: "系统", icon: Settings },
  { key: "system", label: "系统", title: "系统", group: "系统", icon: Wrench },
];

const NAV_GROUPS = computed(() => {
  const groups: Array<{ label: string; items: NavItem[] }> = [];
  for (const item of NAV_ITEMS) {
    const last = groups[groups.length - 1];
    if (last && last.label === item.group) last.items.push(item);
    else groups.push({ label: item.group, items: [item] });
  }
  return groups;
});

const TAB_KEYS: TabKey[] = [
  "overview",
  "logs",
  "blacklist",
  "subscriptions",
  "backends",
  "converters",
  "rules",
  "simulate",
  "convert",
  "settings",
  "system",
];

function readTabFromHash(): TabKey {
  const key = window.location.hash.replace(/^#\/?/, "");
  return TAB_KEYS.includes(key as TabKey) ? (key as TabKey) : "overview";
}

const activeTab = ref<TabKey>(readTabFromHash());
const mainRef = ref<HTMLElement | null>(null);
let disposeTableScrollMask: (() => void) | null = null;

watch(activeTab, (tab) => {
  mainRef.value?.scrollTo({ top: 0 });
  const nextHash = `#${tab}`;
  if (window.location.hash !== nextHash) {
    window.history.replaceState(null, "", `${window.location.pathname}${window.location.search}${nextHash}`);
  }
});
const checkingAuth = ref(true);
const authenticated = ref(false);
const authRequired = ref(false);
const appVersion = ref("");

const stats = ref<DashboardStats | null>(null);
const overviewHours = ref(24);
const pool = ref<BackendListResponse | null>(null);
const loadingOverview = ref(false);
let overviewRefreshing = false;
let overviewRefreshPending: boolean | null = null;
let overviewTimer: ReturnType<typeof setInterval> | null = null;
const BACKGROUND_REFRESH_MS = 15000;

function startBackgroundRefresh() {
  stopBackgroundRefresh();
  overviewTimer = setInterval(() => {
    if (!authenticated.value || document.hidden) return;
    void refreshOverview(true);
  }, BACKGROUND_REFRESH_MS);
}

function stopBackgroundRefresh() {
  if (overviewTimer) {
    clearInterval(overviewTimer);
    overviewTimer = null;
  }
}

function handleVisibilityChange() {
  if (!document.hidden && authenticated.value) void refreshOverview(true);
}

const logPreset = ref<{ ip?: string; domain?: string; subId?: string; target?: string } | null>(null);
const blacklistRef = ref<InstanceType<typeof BlacklistView> | null>(null);

const banModal = ref<{
  open: boolean;
  type: BlacklistType;
  pattern: string;
  reason: string;
}>({ open: false, type: "ip", pattern: "", reason: "" });
const banSubmitting = ref(false);

interface ToastAction {
  label: string;
  onClick: () => void;
}
interface ToastItem {
  id: number;
  message: string;
  tone: "ok" | "err" | "info";
  action?: ToastAction;
}
interface ActionToastPayload {
  message: string;
  actionLabel: string;
  duration?: number;
  onAction: () => void;
}
const toasts = ref<ToastItem[]>([]);
let toastSeq = 0;
let promptToastId: number | null = null;
const toastTimers = new Map<number, ReturnType<typeof setTimeout>>();

function dismissToast(id: number) {
  const timer = toastTimers.get(id);
  if (timer) clearTimeout(timer);
  toastTimers.delete(id);
  if (promptToastId === id) promptToastId = null;
  toasts.value = toasts.value.filter((item) => item.id !== id);
}

function pushToast(item: ToastItem, duration: number): number {
  toasts.value = [...toasts.value.slice(-3), item];
  const timer = setTimeout(() => dismissToast(item.id), duration);
  toastTimers.set(item.id, timer);
  return item.id;
}

function notify(message: string, tone: "ok" | "err" = "ok") {
  pushToast({ id: ++toastSeq, message, tone }, tone === "err" ? 5000 : 3200);
}

function notifyAction(payload: ActionToastPayload) {
  const id = pushToast(
    {
      id: ++toastSeq,
      message: payload.message,
      tone: "info",
      action: { label: payload.actionLabel, onClick: payload.onAction },
    },
    payload.duration ?? 8000,
  );
  promptToastId = id;
}

function dismissPromptToast() {
  if (promptToastId !== null) dismissToast(promptToastId);
}

function runToastAction(item: ToastItem) {
  const action = item.action;
  dismissToast(item.id);
  action?.onClick();
}

// Unsaved-change guard: views with saveable drafts report their dirty state here.
const dirtyByTab = reactive<Partial<Record<TabKey, boolean>>>({});
const dirtyCountByTab = reactive<Partial<Record<TabKey, number>>>({});
const pendingLeave = shallowRef<(() => void) | null>(null);
const activeDirty = computed(() => Boolean(dirtyByTab[activeTab.value]));
const activeDirtyCount = computed(() => dirtyCountByTab[activeTab.value] ?? 0);

const drawerOpen = ref(false);
const currentNav = computed(() => NAV_ITEMS.find((item) => item.key === activeTab.value) ?? NAV_ITEMS[0]!);
const versionLabel = computed(() => formatVersionLabel(appVersion.value));

function applyVersion(version: string | undefined) {
  const next = (version ?? "").trim();
  if (next) appVersion.value = next;
}

const backendPill = computed(() => {
  if (!pool.value) return { label: "检测中", dotClass: "bg-ink-3" };
  const { healthy, enabled } = pool.value.summary;
  if (enabled === 0) return { label: "后端未启用", dotClass: "bg-ink-3" };
  if (healthy > 0) return { label: `${healthy}/${enabled} 在线`, dotClass: "bg-ok st-dot--pulse" };
  return { label: "后端离线", dotClass: "bg-danger" };
});

function handleDirtyChange(tab: TabKey, dirty: boolean, count = 0) {
  dirtyByTab[tab] = dirty;
  dirtyCountByTab[tab] = dirty ? count : 0;
}

function requestLeave(action: () => void) {
  if (activeDirty.value) {
    pendingLeave.value = action;
    return;
  }
  action();
}

function confirmLeave() {
  const action = pendingLeave.value;
  pendingLeave.value = null;
  if (!action) return;
  dirtyByTab[activeTab.value] = false;
  dirtyCountByTab[activeTab.value] = 0;
  action();
}

function refreshOnEnter(key: TabKey) {
  if (key === "overview" || key === "backends") void refreshOverview();
}

function selectTab(key: TabKey) {
  drawerOpen.value = false;
  if (key === activeTab.value) {
    refreshOnEnter(key);
    return;
  }
  requestLeave(() => {
    activeTab.value = key;
    refreshOnEnter(key);
  });
}

function handleBeforeUnload(event: BeforeUnloadEvent) {
  if (!activeDirty.value) return;
  event.preventDefault();
  event.returnValue = "";
}

function handleDocumentKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") drawerOpen.value = false;
}

async function refreshOverview(silent = false) {
  if (overviewRefreshing) {
    overviewRefreshPending =
      overviewRefreshPending === false || !silent ? false : overviewRefreshPending ?? true;
    return;
  }
  overviewRefreshing = true;
  if (!silent) loadingOverview.value = true;
  try {
    const [s, b] = await Promise.all([api.stats(overviewHours.value), api.backends()]);
    stats.value = s;
    pool.value = b;
  } catch (err) {
    if (!silent) {
      notify(`加载概览失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
    }
  } finally {
    overviewRefreshing = false;
    if (!silent) loadingOverview.value = false;
    const pending = overviewRefreshPending;
    overviewRefreshPending = null;
    if (pending !== null) void refreshOverview(pending);
  }
}

function changeOverviewHours(hours: number) {
  if (overviewHours.value === hours) return;
  overviewHours.value = hours;
  void refreshOverview();
}

async function checkAuth() {
  checkingAuth.value = true;
  try {
    const state = await api.me();
    authenticated.value = state.authenticated;
    authRequired.value = state.authRequired;
    applyVersion(state.version);
    if (state.authenticated) {
      await refreshOverview();
      startBackgroundRefresh();
    }
  } catch {
    authenticated.value = false;
  } finally {
    checkingAuth.value = false;
  }
}

async function handleAuthenticated(state?: AuthState) {
  if (state) applyVersion(state.version);
  authenticated.value = true;
  authRequired.value = true;
  await refreshOverview();
  startBackgroundRefresh();
}

async function performLogout() {
  stopBackgroundRefresh();
  await api.logout().catch(() => {});
  authenticated.value = false;
  drawerOpen.value = false;
  activeTab.value = "overview";
  dirtyByTab.overview = false;
  dirtyByTab.backends = false;
  dirtyByTab.settings = false;
  dirtyByTab.converters = false;
  stats.value = null;
  pool.value = null;
}

function handleLogout() {
  requestLeave(() => {
    void performLogout();
  });
}

function handleAuthExpired() {
  if (checkingAuth.value) return;
  stopBackgroundRefresh();
  authenticated.value = false;
  authRequired.value = true;
  stats.value = null;
  pool.value = null;
  drawerOpen.value = false;
  pendingLeave.value = null;
  banModal.value.open = false;
  activeTab.value = "overview";
  dirtyByTab.overview = false;
  dirtyByTab.backends = false;
  dirtyByTab.settings = false;
  dirtyByTab.converters = false;
  dirtyCountByTab.overview = 0;
  dirtyCountByTab.backends = 0;
  dirtyCountByTab.settings = 0;
  dirtyCountByTab.converters = 0;
}

function openQuickBan(payload: { type: BlacklistType; pattern: string; reason: string }) {
  banModal.value = { open: true, type: payload.type, pattern: payload.pattern, reason: payload.reason };
}

function openAddRule(type: BlacklistType = "ip") {
  banModal.value = { open: true, type, pattern: "", reason: "" };
}

async function submitBan(payload: BlacklistInput) {
  if (banSubmitting.value) return;
  banSubmitting.value = true;
  try {
    await api.addBlacklist(payload);
    banModal.value.open = false;
    notify(`已加入黑名单：${payload.pattern}`, "ok");
    refreshOverview();
    blacklistRef.value?.reload();
  } catch (err) {
    notify(`添加黑名单失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    banSubmitting.value = false;
  }
}

function jumpToLogs(filter: { ip?: string; domain?: string; subId?: string; target?: string }) {
  requestLeave(() => {
    logPreset.value = filter;
    activeTab.value = "logs";
  });
}

function handleConfigImported() {
  refreshOverview();
}

onMounted(() => {
  window.addEventListener("sg-auth-expired", handleAuthExpired);
  window.addEventListener("beforeunload", handleBeforeUnload);
  document.addEventListener("keydown", handleDocumentKeydown);
  document.addEventListener("visibilitychange", handleVisibilityChange);
  disposeTableScrollMask = initTableScrollMask();
  checkAuth();
});

onBeforeUnmount(() => {
  stopBackgroundRefresh();
  window.removeEventListener("sg-auth-expired", handleAuthExpired);
  window.removeEventListener("beforeunload", handleBeforeUnload);
  document.removeEventListener("keydown", handleDocumentKeydown);
  document.removeEventListener("visibilitychange", handleVisibilityChange);
  disposeTableScrollMask?.();
  disposeTableScrollMask = null;
  for (const timer of toastTimers.values()) clearTimeout(timer);
  toastTimers.clear();
});
</script>

<template>
  <div v-if="checkingAuth" class="st-root st-boot">
    <div class="st-boot-inner">
      <BrandMark size="lg" />
      <div class="st-boot-text"><span class="st-spinner" />正在加载后台...</div>
    </div>
  </div>

  <LoginView v-else-if="!authenticated" @authenticated="handleAuthenticated" />

  <div v-else class="st-root st-console">
    <aside class="st-sidebar">
      <div class="st-sidebar-head">
        <BrandMark size="sm" />
        <div class="st-sidebar-brand">
          <span class="st-sidebar-name">Subgate</span>
          <span v-if="versionLabel" class="st-version-pill" :title="`当前版本 ${versionLabel}`">{{ versionLabel }}</span>
        </div>
      </div>

      <nav class="st-sidebar-nav" aria-label="主导航">
        <template v-for="group in NAV_GROUPS" :key="group.label">
          <div class="st-nav-caption">{{ group.label }}</div>
          <button
            v-for="item in group.items"
            :key="item.key"
            type="button"
            class="st-nav-item"
            :class="{ 'st-nav-item--active': activeTab === item.key }"
            @click="selectTab(item.key)"
          >
            <component :is="item.icon" class="st-nav-ico" />
            <span class="st-nav-label">{{ item.label }}</span>
          </button>
        </template>
      </nav>
    </aside>

    <div class="st-workspace">
      <header class="st-topbar">
        <button
          type="button"
          class="st-icon-btn st-burger"
          :aria-label="drawerOpen ? '关闭导航' : '打开导航'"
          @click="drawerOpen = !drawerOpen"
        >
          <Menu v-if="!drawerOpen" class="h-4 w-4" />
          <X v-else class="h-4 w-4" />
        </button>
        <span class="st-topbar-group">{{ currentNav.group }}</span>
        <h1 class="st-topbar-title">{{ currentNav.title }}</h1>
        <div class="st-topbar-actions">
          <button
            type="button"
            class="st-topbar-status"
            :title="backendPill.label + ' · 查看运行概览'"
            @click="selectTab('overview')"
          >
            <span class="st-dot" :class="backendPill.dotClass" />
            <span class="st-topbar-status-text">{{ backendPill.label }}</span>
          </button>
          <ThemeToggle />
          <button
            v-if="authRequired"
            type="button"
            class="st-icon-btn st-topbar-logout"
            title="退出登录"
            aria-label="退出登录"
            @click="handleLogout"
          >
            <LogOut class="h-4 w-4" />
          </button>
        </div>
      </header>

      <main ref="mainRef" class="st-main">
          <OverviewView
            v-if="activeTab === 'overview'"
            key="overview"
            :stats="stats"
            :pool="pool"
            :loading="loadingOverview"
            @refresh="refreshOverview"
            @jump-to-logs="jumpToLogs"
            @quick-ban="openQuickBan"
            @notify="notify"
            :hours="overviewHours"
            @change-hours="changeOverviewHours"
            @manage-backends="selectTab('backends')"
            @manage-converters="selectTab('converters')"
          />

          <LogsView
            v-else-if="activeTab === 'logs'"
            key="logs"
            :preset-filter="logPreset"
            :backends="pool?.items ?? []"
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

          <SubscriptionsView
            v-else-if="activeTab === 'subscriptions'"
            key="subscriptions"
            @quick-ban="openQuickBan"
            @notify="notify"
          />

          <BackendsView
            v-else-if="activeTab === 'backends'"
            key="backends"
            :pool="pool"
            :loading="loadingOverview"
            @refresh="refreshOverview"
            @notify="notify"
            @manage-converters="selectTab('converters')"
            @open-routing="selectTab('rules')"
            @dirty-change="(dirty, count) => handleDirtyChange('backends', dirty, count)"
          />

          <ConvertersView
            v-else-if="activeTab === 'converters' || activeTab === 'rules' || activeTab === 'simulate'"
            :key="activeTab"
            :mode="activeTab === 'rules' ? 'rules' : activeTab === 'simulate' ? 'simulate' : 'all'"
            @notify="notify"
            @refresh="refreshOverview"
            @dirty-change="(dirty, count) => handleDirtyChange(activeTab, dirty, count)"
          />

          <ConvertTestView
            v-else-if="activeTab === 'convert'"
            key="convert"
            @prompt="notifyAction"
            @dismiss-prompt="dismissPromptToast"
          />

          <SettingsView
            v-else-if="activeTab === 'settings'"
            key="settings"
            :version="appVersion"
            @notify="notify"
            @open-converters="selectTab('converters')"
            @dirty-change="(dirty, count) => handleDirtyChange('settings', dirty, count)"
          />

          <SystemView
            v-else-if="activeTab === 'system'"
            key="system"
            @notify="notify"
            @config-imported="handleConfigImported"
          />
      </main>
    </div>

    <Transition name="st-drawer">
      <div v-if="drawerOpen" class="st-drawer-backdrop" @click.self="drawerOpen = false">
        <aside id="st-mobile-drawer" class="st-mobile-drawer" role="dialog" aria-label="导航菜单">
          <div class="st-sidebar-head">
            <BrandMark size="sm" />
            <div class="st-sidebar-brand">
              <span class="st-sidebar-name">Subgate</span>
              <span v-if="versionLabel" class="st-version-pill">{{ versionLabel }}</span>
            </div>
            <button type="button" class="st-icon-btn" aria-label="关闭导航" @click="drawerOpen = false">
              <X class="h-4 w-4" />
            </button>
          </div>
          <nav class="st-sidebar-nav" aria-label="主导航">
            <template v-for="group in NAV_GROUPS" :key="group.label">
              <div class="st-nav-caption">{{ group.label }}</div>
              <button
                v-for="item in group.items"
                :key="item.key"
                type="button"
                class="st-nav-item"
                :class="{ 'st-nav-item--active': activeTab === item.key }"
                @click="selectTab(item.key)"
              >
                <component :is="item.icon" class="st-nav-ico" />
                <span class="st-nav-label">{{ item.label }}</span>
              </button>
            </template>
          </nav>
        </aside>
      </div>
    </Transition>

    <QuickBanModal
      :open="banModal.open"
      :initial-type="banModal.type"
      :initial-pattern="banModal.pattern"
      :initial-reason="banModal.reason"
      :submitting="banSubmitting"
      @close="banModal.open = false"
      @submit="submitBan"
    />

    <ConfirmDialog
      :open="pendingLeave !== null"
      title="放弃未保存的修改？"
      :message="`当前页面还有 ${activeDirtyCount} 项未保存的更改，离开后将丢失。`"
      confirm-label="放弃修改并离开"
      cancel-label="继续编辑"
      @update:open="(value) => !value && (pendingLeave = null)"
      @confirm="confirmLeave"
    />

    <div class="st-toasts" aria-live="polite" aria-atomic="false">
      <TransitionGroup name="st-toast">
        <div v-for="item in toasts" :key="item.id" class="st-toast" :class="`st-toast--${item.tone}`" role="status">
          <Info v-if="item.tone === 'info'" class="st-toast-icon text-brand-text" />
          <CheckCircle2 v-else-if="item.tone !== 'err'" class="st-toast-icon text-ok" />
          <AlertCircle v-else class="st-toast-icon text-danger" />
          <span class="st-toast-message">{{ item.message }}</span>
          <button
            v-if="item.action"
            type="button"
            class="st-toast-action"
            @click="runToastAction(item)"
          >
            {{ item.action.label }}
          </button>
          <button type="button" class="st-toast-close" aria-label="关闭提示" @click="dismissToast(item.id)">
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
      </TransitionGroup>
    </div>
  </div>
</template>
