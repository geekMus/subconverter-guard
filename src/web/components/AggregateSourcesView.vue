<script setup lang="ts">
import type { AggSourceInput, AggSourceView } from "@shared/types";
import {
  CheckCircle2,
  CircleAlert,
  Database,
  Pencil,
  Plus,
  RefreshCw,
  Rss,
  Trash2,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { formatBytes, formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const items = ref<AggSourceView[]>([]);
const loading = ref(true);
const ready = ref(false);
const refreshingId = ref<number | null>(null);
const refreshingAll = ref(false);

const formOpen = ref(false);
const editing = ref<AggSourceView | null>(null);
const form = reactive({
  name: "",
  url: "",
  userAgent: "",
  note: "",
  enabled: true,
});
const formError = ref("");
const saving = ref(false);
const pendingDelete = ref<AggSourceView | null>(null);
const deleting = ref(false);

const summary = computed(() => {
  const list = items.value;
  return {
    total: list.length,
    enabled: list.filter((item) => item.enabled).length,
    nodes: list.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
    errors: list.filter((item) => item.lastStatus === "error").length,
  };
});

async function load() {
  loading.value = true;
  try {
    const res = await api.aggSources();
    items.value = res.items;
  } catch (err) {
    emit("notify", `加载订阅源失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

function openCreate() {
  editing.value = null;
  Object.assign(form, { name: "", url: "", userAgent: "", note: "", enabled: true });
  formError.value = "";
  formOpen.value = true;
}

function openEdit(item: AggSourceView) {
  editing.value = item;
  Object.assign(form, {
    name: item.name,
    url: item.url,
    userAgent: item.userAgent,
    note: item.note,
    enabled: item.enabled,
  });
  formError.value = "";
  formOpen.value = true;
}

function closeForm() {
  if (saving.value) return;
  formOpen.value = false;
}

async function submitForm() {
  if (saving.value) return;
  const url = form.url.trim();
  if (!url) {
    formError.value = "请填写订阅地址";
    return;
  }
  const payload: AggSourceInput = {
    name: form.name.trim() || undefined,
    url,
    userAgent: form.userAgent.trim(),
    note: form.note.trim(),
    enabled: form.enabled,
  };
  saving.value = true;
  formError.value = "";
  try {
    const saved = editing.value
      ? await api.updateAggSource(editing.value.id, payload)
      : await api.createAggSource(payload);
    formOpen.value = false;
    if (saved.lastStatus === "error") {
      emit("notify", `订阅源「${saved.name}」已保存，但抓取失败：${saved.lastError || "未知错误"}`, "err");
    } else {
      emit("notify", editing.value ? `订阅源「${saved.name}」已更新` : `订阅源「${saved.name}」已添加`, "ok");
    }
    await load();
  } catch (err) {
    formError.value = err instanceof Error ? err.message : "保存订阅源失败";
  } finally {
    saving.value = false;
  }
}

function statusMeta(item: AggSourceView): { label: string; className: string } {
  if (!item.enabled) return { label: "已停用", className: "" };
  if (item.lastStatus === "error") return { label: "抓取失败", className: "st-pill--danger" };
  if (item.lastStatus === "ok") return { label: "正常", className: "st-pill--ok" };
  return { label: "未刷新", className: "st-pill--warn" };
}

function trafficText(item: AggSourceView): string {
  if (item.total == null || item.total <= 0) return "未提供流量信息";
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return `${formatBytes(used)} / ${formatBytes(item.total)}`;
}

function trafficPercent(item: AggSourceView): number | null {
  if (item.total == null || item.total <= 0) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return Math.min(100, Math.round((used / item.total) * 100));
}

function expireText(item: AggSourceView): string {
  if (item.expireAt == null || item.expireAt <= 0) return "未提供到期时间";
  return `到期 ${formatFullTime(item.expireAt * 1000)}`;
}

async function refreshOne(item: AggSourceView) {
  if (refreshingId.value !== null || refreshingAll.value) return;
  refreshingId.value = item.id;
  try {
    const res = await api.refreshAggSource(item.id);
    items.value = items.value.map((row) => (row.id === res.source.id ? res.source : row));
    if (res.ok) {
      emit("notify", `已刷新「${res.source.name}」：${res.source.nodeCount} 个节点`, "ok");
    } else {
      emit("notify", `刷新「${res.source.name}」失败：${res.error || "未知错误"}`, "err");
    }
  } catch (err) {
    emit("notify", `刷新失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    refreshingId.value = null;
  }
}

async function refreshAll() {
  if (refreshingAll.value) return;
  refreshingAll.value = true;
  try {
    const res = await api.refreshAllAggSources();
    items.value = res.items;
    emit(
      "notify",
      res.failed > 0
        ? `已刷新 ${res.refreshed} 个订阅源，${res.failed} 个失败`
        : `已刷新全部订阅源（${res.refreshed} 个）`,
      res.failed > 0 ? "err" : "ok",
    );
  } catch (err) {
    emit("notify", `刷新全部失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    refreshingAll.value = false;
  }
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteAggSource(target.id);
    pendingDelete.value = null;
    emit("notify", `已删除订阅源「${target.name}」`, "ok");
    await load();
  } catch (err) {
    emit("notify", `删除失败：${err instanceof Error ? err.message : "未知错误"}`, "err");
  } finally {
    deleting.value = false;
  }
}

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" label="正在加载订阅源..." />
    <template v-else>
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--blue"><Rss class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h2 class="st-card-title">订阅源</h2>
            <p class="st-card-meta">
              添加机场订阅地址，后台会按设置的 User-Agent 抓取并解析节点，供聚合分组组合与转发。每 6 小时自动刷新，也可手动刷新。
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton :disabled="refreshingAll || items.length === 0" variant="quiet" size="sm" @click="refreshAll">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshingAll }" />
            {{ refreshingAll ? "刷新中..." : "刷新全部" }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            添加订阅源
          </UiButton>
        </div>
      </section>

      <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--blue"><Rss class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">订阅源</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.total }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--green"><CheckCircle2 class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">已启用</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.enabled }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--teal"><Database class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">解析节点</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.nodes }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon" :class="summary.errors > 0 ? 'st-head-icon--rose' : 'st-head-icon--amber'">
            <CircleAlert class="h-3.5 w-3.5" />
          </span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">抓取异常</p>
            <p class="mono text-[18px] font-semibold leading-tight" :class="summary.errors > 0 ? 'text-danger' : 'text-ink'">
              {{ summary.errors }}
            </p>
          </div>
        </div>
      </div>

      <div v-if="loading && items.length === 0" class="st-card p-6 text-center text-xs text-ink-3">
        正在读取订阅源...
      </div>
      <div v-else-if="items.length === 0" class="st-card">
        <EmptyState
          :icon="Rss"
          title="还没有订阅源"
          description="添加机场订阅地址后，可在「聚合分组」里组合并生成私有订阅链接。"
        >
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            添加订阅源
          </UiButton>
        </EmptyState>
      </div>

      <div v-else class="st-auto-grid">
        <article
          v-for="item in items"
          :key="item.id"
          class="st-card flex flex-col p-4"
          :class="{ 'opacity-75': !item.enabled }"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex min-w-0 items-start gap-2.5">
              <span
                class="st-head-icon mt-0.5"
                :class="item.lastStatus === 'error' ? 'st-head-icon--rose' : item.enabled ? 'st-head-icon--blue' : 'st-head-icon--amber'"
              >
                <Rss class="h-3.5 w-3.5" />
              </span>
              <div class="min-w-0">
                <h3 class="break-words font-display text-[0.98rem] font-semibold text-ink">{{ item.name }}</h3>
                <p class="mono mt-0.5 truncate text-[11px] text-ink-3" :title="item.host">{{ item.host || "未知域名" }}</p>
              </div>
            </div>
            <el-tag class="st-pill st-pill--dot shrink-0" :class="statusMeta(item).className">
              {{ statusMeta(item).label }}
            </el-tag>
          </div>

          <p v-if="item.note" class="mt-2 line-clamp-2 text-[11.5px] leading-relaxed text-ink-2">{{ item.note }}</p>

          <dl class="mt-3 grid grid-cols-3 gap-2 rounded-field border border-line bg-soft px-3 py-2.5 text-[11px]">
            <div class="min-w-0">
              <dt class="text-ink-3">节点数</dt>
              <dd class="mono mt-0.5 truncate font-semibold text-ink">{{ item.nodeCount }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-ink-3">格式</dt>
              <dd class="mono mt-0.5 truncate text-ink-2" :title="item.format">{{ item.format || "—" }}</dd>
            </div>
            <div class="min-w-0">
              <dt class="text-ink-3">最近刷新</dt>
              <dd class="mt-0.5 truncate text-ink-2" :title="item.lastFetchAt ? formatFullTime(item.lastFetchAt) : ''">
                {{ item.lastFetchAt ? formatTime(item.lastFetchAt) : "尚未刷新" }}
              </dd>
            </div>
          </dl>

          <div class="mt-2.5 space-y-1.5 text-[11.5px] text-ink-2">
            <p class="flex flex-wrap items-center justify-between gap-2">
              <span>{{ trafficText(item) }}</span>
              <span v-if="trafficPercent(item) !== null" class="mono text-[11px] text-ink-3">
                {{ trafficPercent(item) }}%
              </span>
            </p>
            <div v-if="trafficPercent(item) !== null" class="h-1.5 overflow-hidden rounded-full bg-line">
              <div
                class="h-full rounded-full"
                :class="trafficPercent(item)! >= 90 ? 'bg-danger' : trafficPercent(item)! >= 70 ? 'bg-warn' : 'bg-brand'"
                :style="{ width: trafficPercent(item) + '%' }"
              />
            </div>
            <p class="text-[11px] text-ink-3">{{ expireText(item) }}</p>
          </div>

          <p v-if="item.lastError" class="mt-2.5 line-clamp-2 rounded-field bg-danger-soft px-2.5 py-1.5 text-[11px] leading-relaxed break-all text-danger" :title="item.lastError">
            {{ item.lastError }}
          </p>

          <div class="mt-auto flex flex-wrap items-center gap-1.5 pt-3">
            <UiButton
              variant="quiet"
              size="sm"
              :disabled="refreshingId === item.id || refreshingAll"
              @click="refreshOne(item)"
            >
              <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': refreshingId === item.id }" />
              {{ refreshingId === item.id ? "刷新中..." : "刷新" }}
            </UiButton>
            <UiButton variant="ghost" size="sm" @click="openEdit(item)">
              <Pencil class="h-3 w-3" />
              编辑
            </UiButton>
            <UiButton variant="ghost" size="sm" class="ml-auto text-danger hover:text-danger" @click="pendingDelete = item">
              <Trash2 class="h-3 w-3" />
              删除
            </UiButton>
          </div>
        </article>
      </div>
    </template>

    <UiDialog
      :open="formOpen"
      :title="editing ? '编辑订阅源' : '添加订阅源'"
      description="支持 Clash YAML、Sing-box、Base64 节点列表等常见订阅格式"
      size="md"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-source-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label">订阅源名称</label>
          <el-input v-model="form.name" maxlength="60" placeholder="例如 机场 A（留空则使用域名）" />
        </div>
        <div>
          <label class="st-label st-label--required">订阅地址</label>
          <el-input
            v-model="form.url"
            class="mono"
            placeholder="https://sub.example.com/api/v1/client/subscribe?token=..."
            spellcheck="false"
            autocomplete="off"
          />
          <p class="st-hint">仅支持 http/https。添加或修改地址后会自动抓取一次节点与流量信息。</p>
        </div>
        <div>
          <label class="st-label">User-Agent（可选）</label>
          <el-input v-model="form.userAgent" maxlength="256" placeholder="留空使用 clash-verge/v2.6.0" spellcheck="false" />
          <p class="st-hint">部分机场按 User-Agent 返回不同格式或限制订阅，可按需填写。</p>
        </div>
        <div>
          <label class="st-label">备注</label>
          <el-input v-model="form.note" maxlength="120" placeholder="价格、到期提醒、官网等（可选）" />
        </div>
        <div class="flex items-center justify-between gap-4 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-xs font-medium text-ink">启用订阅源</p>
            <p class="st-hint !mb-0 !mt-0.5">停用后不会自动刷新，也不会被聚合分组输出。</p>
          </div>
          <UiSwitch v-model="form.enabled" label="启用订阅源" />
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">取消</UiButton>
        <UiButton type="submit" form="agg-source-form" variant="primary" size="sm" :loading="saving">
          <template v-if="!saving">{{ editing ? "保存并刷新" : "添加并抓取" }}</template>
          <template v-else>{{ editing ? "保存中..." : "抓取中..." }}</template>
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      title="删除订阅源"
      :message="pendingDelete ? '确认删除订阅源「' + pendingDelete.name + '」吗？聚合分组中对该订阅源的引用会一并移除。' : ''"
      confirm-label="删除订阅源"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>
