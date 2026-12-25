<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AnnouncementItem, AnnouncementLevel } from "@shared/types";
import {
  CircleAlert,
  CircleCheck,
  Clock,
  Info,
  Megaphone,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
  TriangleAlert,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { formatFullTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiTextarea from "./ui/UiTextarea.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const MAX_TITLE_CHARS = 120;
const MAX_CONTENT_CHARS = 4_000;
const MAX_ITEMS = 20;
const LEVEL_VALUES: AnnouncementLevel[] = ["info", "success", "warning", "danger"];

type NoticeStatus = "active" | "scheduled" | "ended" | "disabled";

const items = ref<AnnouncementItem[]>([]);
const loading = ref(true);
const ready = ref(false);
const nowMs = ref(Date.now());
const savingIds = reactive(new Set<string>());
const pendingDelete = ref<AnnouncementItem | null>(null);
const deleting = ref(false);
let clockTimer: number | undefined;

const levelOptions = computed(() =>
  LEVEL_VALUES.map((value) => ({ value, label: levelLabel(value) })),
);

const summary = computed(() => {
  const list = items.value;
  return {
    total: list.length,
    active: list.filter((item) => statusOf(item) === "active").length,
    scheduled: list.filter((item) => statusOf(item) === "scheduled").length,
    inactive: list.filter((item) => {
      const status = statusOf(item);
      return status === "ended" || status === "disabled";
    }).length,
  };
});

function levelLabel(level: AnnouncementLevel): string {
  switch (level) {
    case "success":
      return t("成功");
    case "warning":
      return t("提醒");
    case "danger":
      return t("重要");
    default:
      return t("信息");
  }
}

function levelIcon(level: AnnouncementLevel) {
  switch (level) {
    case "success":
      return CircleCheck;
    case "warning":
      return TriangleAlert;
    case "danger":
      return CircleAlert;
    default:
      return Info;
  }
}

function levelIconClass(level: AnnouncementLevel): string {
  switch (level) {
    case "success":
      return "st-head-icon--green";
    case "warning":
      return "st-head-icon--amber";
    case "danger":
      return "st-head-icon--rose";
    default:
      return "st-head-icon--blue";
  }
}

function levelPill(level: AnnouncementLevel): string {
  switch (level) {
    case "success":
      return "st-pill--ok";
    case "warning":
      return "st-pill--warn";
    case "danger":
      return "st-pill--danger";
    default:
      return "";
  }
}

function levelAccent(level: AnnouncementLevel): string {
  switch (level) {
    case "success":
      return "var(--st-ok)";
    case "warning":
      return "var(--st-warn)";
    case "danger":
      return "var(--st-danger)";
    default:
      return "var(--st-info)";
  }
}

function levelSoft(level: AnnouncementLevel): string {
  switch (level) {
    case "success":
      return "var(--st-ok-soft)";
    case "warning":
      return "var(--st-warn-soft)";
    case "danger":
      return "var(--st-danger-soft)";
    default:
      return "var(--st-info-soft)";
  }
}

function parseLevel(value: string): AnnouncementLevel {
  return LEVEL_VALUES.includes(value as AnnouncementLevel)
    ? (value as AnnouncementLevel)
    : "info";
}

function statusOf(item: AnnouncementItem): NoticeStatus {
  if (!item.enabled) return "disabled";
  if (item.startAt !== null && item.startAt > nowMs.value) return "scheduled";
  if (item.endAt !== null && item.endAt <= nowMs.value) return "ended";
  return "active";
}

function statusLabel(status: NoticeStatus): string {
  switch (status) {
    case "active":
      return t("展示中");
    case "scheduled":
      return t("待生效");
    case "ended":
      return t("已结束");
    default:
      return t("已停用");
  }
}

function statusPill(status: NoticeStatus): string {
  if (status === "active") return "st-pill--ok";
  if (status === "scheduled") return "st-pill--warn";
  return "";
}

function windowText(item: AnnouncementItem): string {
  const start = item.startAt === null ? t("立即生效") : formatFullTime(item.startAt);
  const end = item.endAt === null ? t("长期有效") : formatFullTime(item.endAt);
  return t("{start} 至 {end}", { start, end });
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : t("未知错误");
}

async function load() {
  loading.value = true;
  try {
    const settings = await api.getSettings();
    items.value = settings.announcements ?? [];
  } catch (err) {
    emit("notify", t("加载公告失败：{reason}", { reason: errorText(err) }), "err");
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

// 公告存在运行时设置里，先取最新设置再合并保存，避免覆盖其他页面刚保存的改动。
async function persist(next: AnnouncementItem[], message: string): Promise<boolean> {
  try {
    const settings = await api.getSettings();
    const saved = await api.saveSettings({ ...settings, announcements: next });
    items.value = saved.announcements ?? [];
    emit("notify", message, "ok");
    return true;
  } catch (err) {
    emit("notify", t("保存公告失败：{reason}", { reason: errorText(err) }), "err");
    return false;
  }
}

async function toggleEnabled(item: AnnouncementItem) {
  if (savingIds.has(item.id)) return;
  savingIds.add(item.id);
  const next = items.value.map((row) =>
    row.id === item.id ? { ...row, enabled: !row.enabled, updatedAt: Date.now() } : row,
  );
  await persist(next, item.enabled ? t("公告已停用") : t("公告已启用"));
  savingIds.delete(item.id);
}

const formOpen = ref(false);
const editingId = ref<string | null>(null);
const formError = ref("");
const saving = ref(false);
const form = reactive({
  title: "",
  content: "",
  level: "info" as AnnouncementLevel,
  enabled: true,
  dismissible: true,
  startAt: "",
  endAt: "",
});

const levelValue = computed({
  get: () => form.level,
  set: (value: string) => {
    form.level = parseLevel(value);
  },
});

function openCreate() {
  if (items.value.length >= MAX_ITEMS) {
    emit("notify", t("最多支持 {max} 条公告，请先删除不用的公告", { max: MAX_ITEMS }), "err");
    return;
  }
  editingId.value = null;
  Object.assign(form, {
    title: "",
    content: "",
    level: "info",
    enabled: true,
    dismissible: true,
    startAt: "",
    endAt: "",
  });
  formError.value = "";
  formOpen.value = true;
}

function openEdit(item: AnnouncementItem) {
  editingId.value = item.id;
  Object.assign(form, {
    title: item.title,
    content: item.content,
    level: item.level,
    enabled: item.enabled,
    dismissible: item.dismissible,
    startAt: toLocalInput(item.startAt),
    endAt: toLocalInput(item.endAt),
  });
  formError.value = "";
  formOpen.value = true;
}

function closeForm() {
  if (saving.value) return;
  formOpen.value = false;
}

function createId(): string {
  return `ann-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

async function submitForm() {
  if (saving.value) return;
  const title = form.title.trim();
  const content = form.content.trim();
  if (!title) {
    formError.value = t("请填写公告标题");
    return;
  }
  if ([...title].length > MAX_TITLE_CHARS) {
    formError.value = t("公告标题不能超过 {max} 个字符", { max: MAX_TITLE_CHARS });
    return;
  }
  if ([...content].length > MAX_CONTENT_CHARS) {
    formError.value = t("公告内容不能超过 {max} 个字符", { max: MAX_CONTENT_CHARS });
    return;
  }
  const startAt = fromLocalInput(form.startAt);
  const endAt = fromLocalInput(form.endAt);
  if (form.startAt.trim() && startAt === null) {
    formError.value = t("请填写有效的生效时间");
    return;
  }
  if (form.endAt.trim() && endAt === null) {
    formError.value = t("请填写有效的结束时间");
    return;
  }
  if (startAt !== null && endAt !== null && endAt <= startAt) {
    formError.value = t("公告结束时间必须晚于开始时间");
    return;
  }
  if (!form.dismissible && endAt === null) {
    formError.value = t("不可关闭的公告需要设置结束时间");
    return;
  }
  const updatedAt = Date.now();
  const next = editingId.value
    ? items.value.map((item) =>
        item.id === editingId.value
          ? {
              ...item,
              title,
              content,
              level: form.level,
              enabled: form.enabled,
              dismissible: form.dismissible,
              startAt,
              endAt,
              updatedAt,
            }
          : item,
      )
    : [
        ...items.value,
        {
          id: createId(),
          title,
          content,
          level: form.level,
          enabled: form.enabled,
          dismissible: form.dismissible,
          startAt,
          endAt,
          updatedAt,
        },
      ];
  saving.value = true;
  formError.value = "";
  const saved = await persist(next, editingId.value ? t("公告已更新") : t("公告已发布"));
  saving.value = false;
  if (saved) formOpen.value = false;
}

function requestDelete(item: AnnouncementItem) {
  pendingDelete.value = item;
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  const saved = await persist(
    items.value.filter((item) => item.id !== target.id),
    t("公告「{title}」已删除", { title: target.title }),
  );
  deleting.value = false;
  if (saved) pendingDelete.value = null;
}

function toLocalInput(ms: number | null): string {
  if (ms === null) return "";
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function fromLocalInput(value: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const parsed = new Date(trimmed).getTime();
  return Number.isFinite(parsed) ? parsed : null;
}

onMounted(() => {
  void load();
  clockTimer = window.setInterval(() => {
    nowMs.value = Date.now();
  }, 30_000);
});

onBeforeUnmount(() => {
  if (clockTimer !== undefined) window.clearInterval(clockTimer);
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('正在加载公告...')" />
    <template v-else>
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--violet"><Megaphone class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("公开页公告") }}</h2>
            <p class="st-card-meta">
              {{ t("在公开页顶部展示维护通知、使用提醒或活动信息。公告按级别优先展示，可设置生效时间窗；访客关闭后，内容再次修改时会重新出现。") }}
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton variant="quiet" size="sm" :disabled="loading" @click="load">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("刷新") }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建公告") }}
          </UiButton>
        </div>
      </section>

      <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--violet"><Megaphone class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("全部公告") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.total }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--green"><CircleCheck class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("展示中") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.active }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--amber"><Clock class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("待生效") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.scheduled }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon" :class="summary.inactive > 0 ? 'st-head-icon--rose' : 'st-head-icon--blue'">
            <CircleAlert class="h-3.5 w-3.5" />
          </span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("已结束或停用") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.inactive }}</p>
          </div>
        </div>
      </div>

      <div v-if="items.length === 0" class="st-card">
        <EmptyState
          :icon="Megaphone"
          :title="t('还没有公告')"
          :description="t('新建一条公告后，开启公开页的访客会在页面顶部看到它；适合维护通知、使用提醒与活动信息。')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("新建公告") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>

      <div v-else class="space-y-3">
        <article
          v-for="item in items"
          :key="item.id"
          class="st-card border-l-[3px] p-4"
          :class="{ 'opacity-75': statusOf(item) === 'disabled' || statusOf(item) === 'ended' }"
          :style="{ borderLeftColor: levelAccent(item.level) }"
        >
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div class="flex min-w-0 items-start gap-2.5">
              <span class="st-head-icon mt-0.5" :class="levelIconClass(item.level)">
                <component :is="levelIcon(item.level)" class="h-3.5 w-3.5" />
              </span>
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <h3 class="break-words font-display text-[0.98rem] font-semibold text-ink">{{ item.title }}</h3>
                  <el-tag class="st-pill st-pill--dot" :class="levelPill(item.level)">{{ levelLabel(item.level) }}</el-tag>
                </div>
                <p class="mt-1.5 line-clamp-3 whitespace-pre-line break-words text-[12px] leading-relaxed text-ink-2">
                  {{ item.content || t("无正文内容") }}
                </p>
              </div>
            </div>
            <div class="flex shrink-0 flex-wrap items-center gap-2">
              <el-tag class="st-pill st-pill--dot" :class="statusPill(statusOf(item))">{{ statusLabel(statusOf(item)) }}</el-tag>
              <UiSwitch
                :model-value="item.enabled"
                :disabled="savingIds.has(item.id)"
                :label="t('启用公告')"
                @update:model-value="toggleEnabled(item)"
              />
            </div>
          </div>

          <dl class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-ink-3">
            <div class="flex items-center gap-1.5">
              <Clock class="h-3 w-3" aria-hidden="true" />
              <span>{{ windowText(item) }}</span>
            </div>
            <div>{{ item.dismissible ? t("访客可关闭") : t("访客不可关闭") }}</div>
            <div>{{ t("更新于 {time}", { time: formatFullTime(item.updatedAt) }) }}</div>
          </dl>

          <div class="mt-3 flex flex-wrap items-center gap-1.5">
            <UiButton variant="ghost" size="sm" @click="openEdit(item)">
              <Pencil class="h-3 w-3" />
              {{ t("编辑") }}
            </UiButton>
            <UiButton variant="ghost" size="sm" class="ml-auto text-danger hover:text-danger" @click="requestDelete(item)">
              <Trash2 class="h-3 w-3" />
              {{ t("删除") }}
            </UiButton>
          </div>
        </article>
      </div>
    </template>

    <UiDialog
      :open="formOpen"
      :title="editingId ? t('编辑公告') : t('新建公告')"
      :description="t('保存后立即生效，访客刷新公开页即可看到。')"
      size="lg"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="announcement-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label st-label--required">{{ t("公告标题") }}</label>
          <el-input v-model="form.title" :maxlength="MAX_TITLE_CHARS" :placeholder="t('例如：今晚 23:00 转换服务维护')" />
          <p class="st-hint">{{ t("必填，最多 {max} 个字符。", { max: MAX_TITLE_CHARS }) }}</p>
        </div>
        <div>
          <label class="st-label">{{ t("公告正文") }}</label>
          <UiTextarea v-model="form.content" :rows="6" :placeholder="t('说明影响范围与预计恢复时间，也可以直接写入公告链接。')" />
          <p class="st-hint">{{ t("支持换行，正文中的 http(s) 链接会在公开页自动变成可点击链接。最多 {max} 个字符。", { max: MAX_CONTENT_CHARS }) }}</p>
        </div>
        <div class="grid gap-4 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("公告级别") }}</label>
            <UiSelect v-model="levelValue" :options="levelOptions" :aria-label="t('公告级别')" />
            <p class="st-hint">{{ t("级别越高的公告越靠前；「重要」用于影响使用的故障或安全提醒。") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("生效时间") }}</label>
            <input v-model="form.startAt" type="datetime-local" class="st-datetime" :aria-label="t('生效时间')" />
            <p class="st-hint">{{ t("留空表示立即生效。") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("结束时间") }}</label>
            <input v-model="form.endAt" type="datetime-local" class="st-datetime" :aria-label="t('结束时间')" />
            <p class="st-hint">{{ t("留空表示长期有效；到时后公开页自动隐藏。") }}</p>
          </div>
        </div>
        <div class="flex items-center justify-between gap-4 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("启用公告") }}</p>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("停用后公开页立即不再展示，配置仍会保留。") }}</p>
          </div>
          <UiSwitch v-model="form.enabled" :label="t('启用公告')" />
        </div>
        <div class="flex items-center justify-between gap-4 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("允许访客关闭") }}</p>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("关闭后访客无法手动隐藏，需要设置结束时间以避免长期占用页面。") }}</p>
          </div>
          <UiSwitch v-model="form.dismissible" :label="t('允许访客关闭')" />
        </div>
        <div>
          <p class="st-label">{{ t("公开页预览") }}</p>
          <div
            class="st-ann-preview"
            :style="{ borderColor: levelAccent(form.level), background: levelSoft(form.level) }"
          >
            <div class="flex items-start gap-2.5">
              <component
                :is="levelIcon(form.level)"
                class="mt-0.5 h-4 w-4 shrink-0"
                :style="{ color: levelAccent(form.level) }"
                aria-hidden="true"
              />
              <div class="min-w-0">
                <p class="break-words text-[13px] font-semibold text-ink">{{ form.title.trim() || t("公告标题") }}</p>
                <p class="mt-1 whitespace-pre-line break-words text-[12px] leading-relaxed text-ink-2">
                  {{ form.content.trim() || t("公告正文") }}
                </p>
              </div>
            </div>
          </div>
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="announcement-form" variant="primary" size="sm" :loading="saving">
          {{ saving ? t("保存中...") : editingId ? t("保存公告") : t("发布公告") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('删除公告')"
      :message="t('确定删除公告「{title}」吗？删除后公开页将不再展示。', { title: pendingDelete?.title ?? '' })"
      :confirm-label="t('删除')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.st-datetime {
  width: 100%;
  min-height: 32px;
  padding: 0 11px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg);
  color: var(--st-ink);
  font: inherit;
  font-size: 12px;
  color-scheme: light dark;
}

.st-datetime:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-ann-preview {
  border: 1px solid var(--st-line);
  border-left-width: 3px;
  border-radius: var(--st-r-lg);
  padding: 10px 12px;
}
</style>
