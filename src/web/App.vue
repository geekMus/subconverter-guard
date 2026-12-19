<script setup lang="ts">
import type { AuthState, BackendListResponse, BlacklistInput, BlacklistType, DashboardStats } from "@shared/types";
import {
  AlertCircle,
  CheckCircle2,
  ChevronRight,
  FlaskConical,
  Gauge,
  LayoutDashboard,
  LogOut,
  ScrollText,
  Server,
  Settings,
  ShieldBan,
  Wrench,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef } from "vue";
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
import ThemeToggle from "./components/ui/ThemeToggle.vue";

type TabKey =
  | "overview"
  | "logs"
  | "blacklist"
  | "subscriptions"
  | "backends"
  | "convert"
  | "settings"
  | "system";

interface NavItem {
  key: TabKey;
  label: string;
  title: string;
  desc: string;
  group: string;
  icon: typeof LayoutDashboard;
}

const NAV_ITEMS: NavItem[] = [
  {
    key: "overview",
    label: "概览",
    title: "运行概览",
    desc: "网关运行状态、请求趋势与后端健康度总览",
    group: "监控",
    icon: LayoutDashboard,
  },
  {
    key: "logs",
    label: "请求日志",
    title: "请求日志",
    desc: "查看每次转换请求的来源、订阅信息、耗时与拦截结果",
    group: "监控",
    icon: ScrollText,
  },
  {
    key: "blacklist",
    label: "黑名单",
    title: "黑名单管理",
    desc: "管理 IP、域名、订阅与客户端标识的访问规则",
    group: "监控",
    icon: ShieldBan,
  },
  {
    key: "subscriptions",
    label: "订阅",
    title: "订阅统计",
    desc: "按订阅 ID 汇总请求次数、流量使用与到期情况",
    group: "监控",
    icon: Gauge,
  },
  {
    key: "backends",
    label: "后端",
    title: "后端节点",
    desc: "配置 subconverter 后端节点、分流策略与结果缓存",
    group: "节点",
    icon: Server,
  },
  {
    key: "convert",
    label: "转换测试",
    title: "转换测试台",
    desc: "在不写入日志的情况下测试订阅转换与节点切换",
    group: "节点",
    icon: FlaskConical,
  },
  {
    key: "settings",
    label: "设置",
    title: "防护与订阅设置",
    desc: "调整访问防护、订阅识别、版本标识与日志备份策略",
    group: "系统",
    icon: Settings,
  },
  {
    key: "system",
    label: "系统",
    title: "系统与账户",
    desc: "账户安全、告警通知、配置迁移与操作记录",
    group: "系统",
    icon: Wrench,
  },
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

const drawerOpen = ref(false);
const mobileShellRef = ref<HTMLElement | null>(null);

const currentNav = computed(
  () =>
    NAV_ITEMS.find((item) => item.key === activeTab.value) ?? NAV_ITEMS[0]!,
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

function handleDocumentPointerDown(event: PointerEvent) {
  if (!drawerOpen.value) return;
  const root = mobileShellRef.value;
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

onMounted(() => {
  window.addEventListener("sg-auth-expired", handleAuthExpired);
  window.addEventListener("beforeunload", handleBeforeUnload);
  document.addEventListener("pointerdown", handleDocumentPointerDown);
  document.addEventListener("keydown", handleDocumentKeydown);
  checkAuth();
});

onBeforeUnmount(() => {
  window.removeEventListener("sg-auth-expired", handleAuthExpired);
  window.removeEventListener("beforeunload", handleBeforeUnload);
  document.removeEventListener("pointerdown", handleDocumentPointerDown);
  document.removeEventListener("keydown", handleDocumentKeydown);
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

  <div v-else class="st-root st-console min-h-screen">
    <aside class="st-sidebar">
      <div class="st-sidebar-head">
        <BrandMark size="sm" />
        <div class="st-sidebar-brand">
          <div class="st-sidebar-name">Subconverter</div>
          <div class="st-sidebar-sub-row">
            <span class="st-sidebar-sub">订阅转换防护后台</span>
            <span v-if="versionLabel" class="st-version-pill" :title="`当前版本 ${versionLabel}`">
              {{ versionLabel }}
            </span>
          </div>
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

      <div class="st-sidebar-foot">
        <button
          type="button"
          class="st-side-status"
          :title="backendPill.label + ' · 查看运行概览'"
          @click="selectTab('overview')"
        >
          <span class="st-side-status-dot">
            <span class="st-dot" :class="backendPill.dotClass" />
          </span>
          <span class="st-side-status-copy">
            <span class="st-side-status-label">后端池</span>
            <span class="st-side-status-value">{{ backendPill.label }}</span>
          </span>
          <ChevronRight class="st-side-status-arrow h-3.5 w-3.5" />
        </button>
        <ThemeToggle variant="tabs" compact class="st-side-theme" />
        <button
          v-if="authRequired"
          type="button"
          class="st-side-logout"
          title="退出登录"
          @click="handleLogout"
        >
          <LogOut class="h-4 w-4 shrink-0" />
          <span>退出登录</span>
        </button>
      </div>
    </aside>

    <div class="st-workspace">
      <div ref="mobileShellRef" class="st-mobile-shell">
        <header class="st-mobilebar">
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
          <BrandMark size="sm" />
          <span class="st-mobilebar-title">{{ currentNav.title }}</span>
          <ThemeToggle variant="icon" />
        </header>

        <Transition name="st-mob-drawer">
          <div v-if="drawerOpen" id="st-mobile-drawer" class="st-mob-drawer" role="dialog" aria-label="导航菜单">
            <nav class="st-mob-drawer-nav" aria-label="主导航">
              <template v-for="group in NAV_GROUPS" :key="group.label">
                <div class="st-mob-drawer-caption">{{ group.label }}</div>
                <button
                  v-for="item in group.items"
                  :key="item.key"
                  type="button"
                  class="st-mob-drawer-item"
                  :class="{ 'st-mob-drawer-item--on': activeTab === item.key }"
                  @click="selectTab(item.key)"
                >
                  <component :is="item.icon" class="h-4 w-4 shrink-0" />
                  <span>{{ item.label }}</span>
                </button>
              </template>
            </nav>
            <div class="st-mob-drawer-prefs">
              <div class="st-mob-drawer-row">
                <span class="st-mob-drawer-row-label">主题</span>
                <ThemeToggle variant="tabs" class="st-mob-drawer-theme" />
              </div>
              <div class="st-mob-drawer-row">
                <span class="st-mob-drawer-row-label">后端池</span>
                <button
                  type="button"
                  class="st-mob-drawer-status"
                  :title="backendPill.label + ' · 查看运行概览'"
                  @click="selectTab('overview')"
                >
                  <span class="st-dot" :class="backendPill.dotClass" />
                  <span class="truncate">{{ backendPill.label }}</span>
                </button>
              </div>
              <button
                v-if="authRequired"
                type="button"
                class="st-mob-drawer-logout"
                @click="handleLogout"
              >
                <LogOut class="h-4 w-4 shrink-0" />
                <span>退出登录</span>
              </button>
            </div>
          </div>
        </Transition>
      </div>

      <main class="st-workspace-main">
        <header class="st-page-header">
          <div class="st-page-header-copy">
            <p class="st-page-eyebrow">{{ currentNav.group }}</p>
            <h1 class="st-page-heading">{{ currentNav.title }}</h1>
            <p class="st-page-desc">{{ currentNav.desc }}</p>
          </div>
        </header>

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

    <Transition name="st-toast">
      <div
        v-if="toast"
        role="status"
        aria-live="polite"
        class="st-toast"
      >
        <CheckCircle2 v-if="toast.tone !== 'err'" class="h-4 w-4 shrink-0 text-ok" />
        <AlertCircle v-else class="h-4 w-4 shrink-0 text-danger" />
        <span class="text-ink">{{ toast.message }}</span>
      </div>
    </Transition>
  </div>
</template>
