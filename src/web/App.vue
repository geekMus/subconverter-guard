<script setup lang="ts">
import type { AuthState, BackendListResponse, BlacklistInput, BlacklistType, DashboardStats } from "@shared/types";
import {
  AlertCircle,
  CheckCircle2,
  FlaskConical,
  Gauge,
  LayoutDashboard,
  LogOut,
  Moon,
  ScrollText,
  Server,
  Settings,
  ShieldBan,
  Sun,
  Wrench,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import { api } from "./api";
import { formatVersionLabel } from "./project";
import BackendsView from "./components/BackendsView.vue";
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

type TabKey =
  | "overview"
  | "logs"
  | "blacklist"
  | "subscriptions"
  | "backends"
  | "convert"
  | "settings"
  | "system";

const NAV_ITEMS: Array<{
  key: TabKey;
  label: string;
  title: string;
  icon: typeof LayoutDashboard;
}> = [
  { key: "overview", label: "概览", title: "运行概览", icon: LayoutDashboard },
  { key: "logs", label: "请求日志", title: "请求日志", icon: ScrollText },
  { key: "blacklist", label: "黑名单", title: "黑名单管理", icon: ShieldBan },
  { key: "subscriptions", label: "订阅", title: "订阅统计", icon: Gauge },
  { key: "backends", label: "后端", title: "后端节点", icon: Server },
  { key: "convert", label: "转换测试", title: "转换测试台", icon: FlaskConical },
  { key: "settings", label: "设置", title: "防护与订阅设置", icon: Settings },
  { key: "system", label: "系统", title: "系统与账户", icon: Wrench },
];

const activeTab = ref<TabKey>("overview");
const checkingAuth = ref(true);
const authenticated = ref(false);
const authRequired = ref(false);
const appVersion = ref("");

const stats = ref<DashboardStats | null>(null);
const pool = ref<BackendListResponse | null>(null);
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

// Unsaved-change guard: views with saveable drafts report their dirty state here.
const dirtyByTab = reactive<Partial<Record<TabKey, boolean>>>({});
const dirtyCountByTab = reactive<Partial<Record<TabKey, number>>>({});
const pendingLeave = shallowRef<(() => void) | null>(null);
const activeDirty = computed(() => Boolean(dirtyByTab[activeTab.value]));
const activeDirtyCount = computed(() => dirtyCountByTab[activeTab.value] ?? 0);

const isDark = ref(true);

const currentNav = computed(
  () =>
    NAV_ITEMS.find((item) => item.key === activeTab.value) ?? {
      key: "overview",
      label: "概览",
      title: "运行概览",
      icon: LayoutDashboard,
    },
);

const versionLabel = computed(() => formatVersionLabel(appVersion.value));

function applyVersion(version: string | undefined) {
  const next = (version ?? "").trim();
  if (next) appVersion.value = next;
}

const backendPill = computed(() => {
  if (!pool.value) return { label: "检测中", dotClass: "bg-ink-3" };
  const { healthy, enabled } = pool.value.summary;
  if (healthy > 0) return { label: `${healthy}/${enabled} 后端在线`, dotClass: "bg-ok st-dot--pulse" };
  return { label: "后端离线", dotClass: "bg-danger" };
});

function applyTheme(dark: boolean) {
  isDark.value = dark;
  document.documentElement.classList.toggle("dark", dark);
  localStorage.setItem("sg_theme", dark ? "dark" : "light");
}

function initPreferences() {
  const savedTheme = localStorage.getItem("sg_theme");
  applyTheme(savedTheme ? savedTheme === "dark" : true);
}

// Sliding active indicators for desktop sidebar / mobile drawer.
const sidebarNavRef = ref<HTMLElement | null>(null);
const sidebarIndicator = reactive({ x: 0, y: 0, w: 0, h: 0, ready: false });
const navAnimate = ref(false);
let navResizeObserver: ResizeObserver | null = null;

const drawerOpen = ref(false);
const topScrolled = ref(false);
const topbarInnerRef = ref<HTMLElement | null>(null);
const drawerNavRef = ref<HTMLElement | null>(null);
const drawerIndicator = reactive({ x: 0, y: 0, w: 0, h: 0, ready: false });
const drawerAnimate = ref(false);

function updateNavIndicators() {
  const side = sidebarNavRef.value;
  if (side) {
    const btn = side.querySelector<HTMLElement>(".st-nav-item--active");
    if (btn) {
      const cr = side.getBoundingClientRect();
      const br = btn.getBoundingClientRect();
      Object.assign(sidebarIndicator, {
        x: br.left - cr.left + side.scrollLeft,
        y: br.top - cr.top + side.scrollTop,
        w: br.width,
        h: br.height,
        ready: true,
      });
    }
  }
}

function updateDrawerIndicator() {
  const nav = drawerNavRef.value;
  if (!nav) return;
  const btn = nav.querySelector<HTMLElement>(".st-mob-drawer-item--on");
  if (!btn) {
    drawerIndicator.ready = false;
    return;
  }
  const nr = nav.getBoundingClientRect();
  const br = btn.getBoundingClientRect();
  Object.assign(drawerIndicator, {
    x: br.left - nr.left + nav.scrollLeft,
    y: br.top - nr.top + nav.scrollTop,
    w: br.width,
    h: br.height,
    ready: true,
  });
}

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

function selectTab(key: TabKey) {
  if (key === activeTab.value) {
    drawerOpen.value = false;
    return;
  }
  requestLeave(() => {
    activeTab.value = key;
    drawerOpen.value = false;
  });
}

function handleBeforeUnload(event: BeforeUnloadEvent) {
  if (!activeDirty.value) return;
  event.preventDefault();
  event.returnValue = "";
}

function observeNavs() {
  navResizeObserver?.disconnect();
  if (typeof ResizeObserver === "undefined") return;
  navResizeObserver = new ResizeObserver(() => updateNavIndicators());
  if (sidebarNavRef.value) navResizeObserver.observe(sidebarNavRef.value);
}

async function initNav() {
  navAnimate.value = false;
  await nextTick();
  updateNavIndicators();
  observeNavs();
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      navAnimate.value = true;
    });
  });
}

watch(
  () => authenticated.value && !checkingAuth.value,
  (showShell) => {
    if (showShell) {
      initNav();
    } else {
      sidebarIndicator.ready = false;
      drawerIndicator.ready = false;
      drawerOpen.value = false;
      navResizeObserver?.disconnect();
    }
  },
);

watch(drawerOpen, async (open) => {
  drawerAnimate.value = false;
  if (!open) {
    drawerIndicator.ready = false;
    return;
  }
  await nextTick();
  updateDrawerIndicator();
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      drawerAnimate.value = true;
      updateDrawerIndicator();
    });
  });
});

watch(activeTab, async () => {
  await nextTick();
  updateNavIndicators();
  if (drawerOpen.value) updateDrawerIndicator();
});

function syncTopScroll() {
  topScrolled.value = window.scrollY > 0;
}

function handleWindowResize() {
  updateNavIndicators();
  syncTopScroll();
  if (drawerOpen.value) {
    if (window.innerWidth >= 1024) {
      drawerOpen.value = false;
    } else {
      updateDrawerIndicator();
    }
  }
}

function handleDocumentPointerDown(event: PointerEvent) {
  if (!drawerOpen.value) return;
  const root = topbarInnerRef.value;
  if (root && event.target instanceof Node && !root.contains(event.target)) {
    drawerOpen.value = false;
  }
}

function handleDocumentKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") drawerOpen.value = false;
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
    const [s, b] = await Promise.all([api.stats(24), api.backends()]);
    stats.value = s;
    pool.value = b;
  } catch (err) {
    notify(`加载概览失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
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
    applyVersion(state.version);
    if (state.authenticated) {
      await refreshOverview();
    }
  } catch {
    authenticated.value = false;
  } finally {
    checkingAuth.value = false;
  }
}

async function handleAuthenticated(state?: AuthState) {
  if (state) {
    applyVersion(state.version);
  }
  authenticated.value = true;
  authRequired.value = true;
  await refreshOverview();
}

async function performLogout() {
  await api.logout().catch(() => {});
  authenticated.value = false;
  drawerOpen.value = false;
  activeTab.value = "overview";
  dirtyByTab.overview = false;
  dirtyByTab.backends = false;
  dirtyByTab.settings = false;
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
  authenticated.value = false;
  authRequired.value = true;
  stats.value = null;
  pool.value = null;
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
  logPreset.value = filter;
  selectTab("logs");
}

function handleConfigImported() {
  refreshOverview();
}

initPreferences();

onMounted(() => {
  window.addEventListener("resize", handleWindowResize);
  window.addEventListener("scroll", syncTopScroll, { passive: true });
  window.addEventListener("pageshow", syncTopScroll);
  window.addEventListener("sg-auth-expired", handleAuthExpired);
  window.addEventListener("beforeunload", handleBeforeUnload);
  document.addEventListener("pointerdown", handleDocumentPointerDown);
  document.addEventListener("keydown", handleDocumentKeydown);
  syncTopScroll();
  checkAuth();
});

onBeforeUnmount(() => {
  window.removeEventListener("resize", handleWindowResize);
  window.removeEventListener("scroll", syncTopScroll);
  window.removeEventListener("pageshow", syncTopScroll);
  window.removeEventListener("sg-auth-expired", handleAuthExpired);
  window.removeEventListener("beforeunload", handleBeforeUnload);
  document.removeEventListener("pointerdown", handleDocumentPointerDown);
  document.removeEventListener("keydown", handleDocumentKeydown);
  navResizeObserver?.disconnect();
});
</script>

<template>
  <div v-if="checkingAuth" class="st-root flex min-h-screen items-center justify-center">
    <div class="relative z-10 flex flex-col items-center gap-3.5">
      <BrandMark size="lg" />
      <div class="flex items-center gap-2 text-xs text-ink-3">
        <span class="st-spinner" />
        正在加载后台...
      </div>
    </div>
  </div>

  <LoginView
    v-else-if="!authenticated"
    :is-dark="isDark"
    @toggle-theme="applyTheme(!isDark)"
    @authenticated="handleAuthenticated"
  />

  <div v-else class="st-root st-console min-h-screen">
    <!-- Desktop rail (floating, aligned with sub2api-web-simple-theme ConsoleShell) -->
    <aside class="st-sidebar">
      <div class="st-sidebar-head">
        <BrandMark size="sm" />
        <div class="min-w-0 flex-1 leading-tight">
          <div
            class="truncate font-display text-[0.82rem] font-semibold tracking-[-0.02em] text-ink"
          >
            Subconverter
          </div>
          <div class="mt-0.5 truncate text-[9.5px] font-medium tracking-[0.04em] text-ink-3">
            订阅转换防护后台
          </div>
        </div>
        <span
          v-if="versionLabel"
          class="st-version-pill"
          :title="`当前版本 ${versionLabel}`"
          >{{ versionLabel }}</span
        >
      </div>

      <nav ref="sidebarNavRef" class="st-sidebar-nav">
        <span
          class="st-nav-indicator"
          :class="{ 'st-nav-indicator--animate': sidebarIndicator.ready && navAnimate }"
          :style="{
            opacity: sidebarIndicator.ready ? 1 : 0,
            transform: `translate(${sidebarIndicator.x}px, ${sidebarIndicator.y}px)`,
            width: `${sidebarIndicator.w}px`,
            height: `${sidebarIndicator.h}px`,
          }"
        />
        <button
          v-for="item in NAV_ITEMS"
          :key="item.key"
          type="button"
          class="st-nav-item"
          :class="{ 'st-nav-item--active': activeTab === item.key }"
          @click="selectTab(item.key)"
        >
          <component :is="item.icon" class="h-4 w-4 shrink-0" />
          {{ item.label }}
        </button>
      </nav>
    </aside>

    <div class="st-workspace">
      <!-- Floating glass topbar: page title pill + utility pills -->
      <header class="st-topbar" :class="{ 'st-topbar--scrolled': topScrolled }">
        <div ref="topbarInnerRef" class="st-topbar-inner">
          <div class="st-page-head">
            <button
              type="button"
              class="st-burger"
              :aria-expanded="drawerOpen"
              aria-controls="st-mobile-drawer"
              :aria-label="drawerOpen ? '关闭导航' : '打开导航'"
              @click="drawerOpen = !drawerOpen"
            >
              <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                <path v-if="!drawerOpen" d="M3.5 6h13M3.5 10h13M3.5 14h13" stroke-linecap="round" />
                <path v-else d="M5.5 5.5l9 9M14.5 5.5l-9 9" stroke-linecap="round" />
              </svg>
            </button>
            <span class="st-page-ico">
              <component :is="currentNav.icon" class="h-4 w-4" />
            </span>
            <h1 class="st-page-title" :title="currentNav.title">{{ currentNav.title }}</h1>
          </div>

          <div class="st-top-actions">
            <button
              type="button"
              class="st-top-pill"
              :title="backendPill.label + ' · 查看运行概览'"
              @click="selectTab('overview')"
            >
              <span class="st-dot" :class="backendPill.dotClass" />
              <span class="hidden lg:inline">{{ backendPill.label }}</span>
            </button>
            <button
              type="button"
              class="st-top-icon st-top-theme"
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
              class="st-top-icon"
              title="退出登录"
              aria-label="退出登录"
              @click="handleLogout"
            >
              <LogOut class="h-4 w-4" />
            </button>
          </div>

          <Transition name="st-mob-drawer">
            <div v-if="drawerOpen" id="st-mobile-drawer" class="st-mob-drawer" role="dialog" aria-label="导航菜单">
              <nav ref="drawerNavRef" class="st-mob-drawer-nav" aria-label="主导航">
                <span
                  class="st-mob-drawer-indicator"
                  :class="{ 'st-mob-drawer-indicator--animate': drawerIndicator.ready && drawerAnimate }"
                  :style="{
                    opacity: drawerIndicator.ready ? 1 : 0,
                    transform: `translate(${drawerIndicator.x}px, ${drawerIndicator.y}px)`,
                    width: `${drawerIndicator.w}px`,
                    height: `${drawerIndicator.h}px`,
                  }"
                />
                <button
                  v-for="item in NAV_ITEMS"
                  :key="item.key"
                  type="button"
                  class="st-mob-drawer-item"
                  :class="{ 'st-mob-drawer-item--on': activeTab === item.key }"
                  @click="selectTab(item.key)"
                >
                  <component :is="item.icon" class="h-[18px] w-[18px] shrink-0" />
                  <span>{{ item.label }}</span>
                </button>
              </nav>
              <div class="st-mob-drawer-prefs">
                <div class="st-mob-drawer-row">
                  <span class="st-mob-drawer-row-label">主题</span>
                  <div class="st-mob-drawer-theme" role="group" aria-label="主题切换">
                    <button
                      type="button"
                      class="st-mob-drawer-theme-btn"
                      :class="{ 'st-mob-drawer-theme-btn--on': !isDark }"
                      @click="applyTheme(false)"
                    >
                      <Sun class="h-3.5 w-3.5" />
                      浅色
                    </button>
                    <button
                      type="button"
                      class="st-mob-drawer-theme-btn"
                      :class="{ 'st-mob-drawer-theme-btn--on': isDark }"
                      @click="applyTheme(true)"
                    >
                      <Moon class="h-3.5 w-3.5" />
                      深色
                    </button>
                  </div>
                </div>
              </div>
            </div>
          </Transition>
        </div>
      </header>

      <!-- Content -->
      <main class="st-workspace-main">
        <Transition name="st-view" mode="out-in">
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
            @manage-backends="selectTab('backends')"
            @navigate="selectTab"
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
            @refresh="refreshOverview"
            @notify="notify"
            @dirty-change="(dirty, count) => handleDirtyChange('backends', dirty, count)"
          />

          <ConvertTestView
            v-else-if="activeTab === 'convert'"
            key="convert"
            :pool="pool"
            @notify="notify"
          />

          <SettingsView
            v-else-if="activeTab === 'settings'"
            key="settings"
            :version="appVersion"
            @notify="notify"
            @dirty-change="(dirty, count) => handleDirtyChange('settings', dirty, count)"
          />

          <SystemView
            v-else-if="activeTab === 'system'"
            key="system"
            :pool="pool"
            @notify="notify"
            @config-imported="handleConfigImported"
          />
        </Transition>
      </main>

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

    <ConfirmDialog
      :open="pendingLeave !== null"
      title="放弃未保存的修改？"
      :message="`当前页面还有 ${activeDirtyCount} 项未保存的更改，离开后将丢失。`"
      confirm-label="放弃修改并离开"
      cancel-label="继续编辑"
      @update:open="(value) => !value && (pendingLeave = null)"
      @confirm="confirmLeave"
    />

    <!-- Toast -->
    <Transition name="st-toast">
      <div
        v-if="toast"
        role="status"
        aria-live="polite"
        class="st-card fixed right-4 bottom-24 z-[70] flex max-w-[min(360px,calc(100vw-2rem))] items-center gap-2.5 px-4 py-3 text-xs font-medium shadow-st-2 lg:bottom-6"
      >
        <CheckCircle2 v-if="toast.tone !== 'err'" class="h-4 w-4 shrink-0 text-ok" />
        <AlertCircle v-else class="h-4 w-4 shrink-0 text-danger" />
        <span class="text-ink">{{ toast.message }}</span>
      </div>
    </Transition>
  </div>
</template>
