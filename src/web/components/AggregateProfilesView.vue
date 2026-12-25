<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggProfileInput, AggProfileView, AggSourceView } from "@shared/types";
import {
  Check,
  CheckCircle2,
  CircleAlert,
  Copy,
  Layers,
  Link2,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Trash2,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openPublicSettings: [section?: "services" | "shortlink"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const profiles = ref<AggProfileView[]>([]);
const sources = ref<AggSourceView[]>([]);
const publicAggregationEnabled = ref(true);
const loading = ref(true);
const ready = ref(false);
const refreshing = ref(false);

const formOpen = ref(false);
const editing = ref<AggProfileView | null>(null);
const form = reactive({
  name: "",
  description: "",
  sourceIds: [] as number[],
  includeKeywords: "",
  excludeKeywords: "",
  regionGroups: true,
  enabled: true,
});
const formError = ref("");
const saving = ref(false);
const pendingAction = ref<{ kind: "delete" | "reset"; profile: AggProfileView } | null>(null);
const confirming = ref(false);

const sourceMap = computed(() => new Map(sources.value.map((source) => [source.id, source])));
const summary = computed(() => ({
  total: profiles.value.length,
  enabled: profiles.value.filter((item) => item.enabled).length,
  nodes: profiles.value.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
  access: profiles.value.reduce((sum, item) => sum + item.accessCount, 0),
}));

const pendingTitle = computed(() =>
  pendingAction.value?.kind === "reset" ? t("重置订阅链接") : t("删除聚合分组"),
);
const pendingMessage = computed(() => {
  const action = pendingAction.value;
  if (!action) return "";
  if (action.kind === "reset") {
    return t("重置后「{name}」的旧订阅链接会立即失效，客户端需要重新填写新链接。", {
      name: action.profile.name,
    });
  }
  return t("确认删除聚合分组「{name}」吗？其订阅链接会立即失效，订阅源不会被删除。", {
    name: action.profile.name,
  });
});
const pendingConfirmLabel = computed(() =>
  pendingAction.value?.kind === "reset" ? t("重置链接") : t("删除分组"),
);

async function load() {
  loading.value = true;
  try {
    const [profileRes, sourceRes, settings] = await Promise.all([
      api.aggProfiles(),
      api.aggSources(),
      api.getSettings().catch(() => null),
    ]);
    profiles.value = profileRes.items;
    sources.value = sourceRes.items;
    if (settings) publicAggregationEnabled.value = settings.publicAggregationEnabled !== false;
  } catch (err) {
    emit(
      "notify",
      t("加载聚合分组失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

async function reload() {
  if (refreshing.value) return;
  refreshing.value = true;
  try {
    await load();
  } finally {
    refreshing.value = false;
  }
}

function sourceNames(profile: AggProfileView): string[] {
  return profile.sourceIds
    .map((id) => sourceMap.value.get(id)?.name)
    .filter((name): name is string => Boolean(name));
}

function sourceMissingCount(profile: AggProfileView): number {
  return profile.sourceIds.filter((id) => !sourceMap.value.has(id)).length;
}

function openCreate() {
  editing.value = null;
  Object.assign(form, {
    name: "",
    description: "",
    sourceIds: sources.value.filter((source) => source.enabled).map((source) => source.id),
    includeKeywords: "",
    excludeKeywords: "",
    regionGroups: true,
    enabled: true,
  });
  formError.value = "";
  formOpen.value = true;
}

function openEdit(profile: AggProfileView) {
  editing.value = profile;
  Object.assign(form, {
    name: profile.name,
    description: profile.description,
    sourceIds: [...profile.sourceIds],
    includeKeywords: profile.includeKeywords,
    excludeKeywords: profile.excludeKeywords,
    regionGroups: profile.regionGroups,
    enabled: profile.enabled,
  });
  formError.value = "";
  formOpen.value = true;
}

function closeForm() {
  if (saving.value) return;
  formOpen.value = false;
}

function selectAllSources() {
  form.sourceIds = sources.value.map((source) => source.id);
}

function clearSources() {
  form.sourceIds = [];
}

async function submitForm() {
  if (saving.value) return;
  const name = form.name.trim();
  if (!name) {
    formError.value = t("请填写聚合分组名称");
    return;
  }
  const payload: AggProfileInput = {
    name,
    description: form.description.trim(),
    sourceIds: [...form.sourceIds],
    includeKeywords: form.includeKeywords,
    excludeKeywords: form.excludeKeywords,
    regionGroups: form.regionGroups,
    enabled: form.enabled,
  };
  saving.value = true;
  formError.value = "";
  try {
    const saved = editing.value
      ? await api.updateAggProfile(editing.value.id, payload)
      : await api.createAggProfile(payload);
    formOpen.value = false;
    emit(
      "notify",
      editing.value
        ? t("聚合分组「{name}」已更新", { name: saved.name })
        : t("聚合分组「{name}」已创建", { name: saved.name }),
      "ok",
    );
    await load();
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("保存聚合分组失败");
  } finally {
    saving.value = false;
  }
}

function copyKey(profile: AggProfileView): string {
  return `agg-profile:${profile.id}`;
}

async function copyLink(profile: AggProfileView) {
  try {
    await copyToClipboard(profile.link);
    markCopied(copyKey(profile));
    emit("notify", t("已复制订阅路径 {link}", { link: profile.link }), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function runPendingAction() {
  const action = pendingAction.value;
  if (!action || confirming.value) return;
  confirming.value = true;
  try {
    if (action.kind === "reset") {
      const updated = await api.resetAggProfileToken(action.profile.id);
      profiles.value = profiles.value.map((item) => (item.id === updated.id ? updated : item));
      emit("notify", t("已重置「{name}」的订阅链接", { name: updated.name }), "ok");
    } else {
      await api.deleteAggProfile(action.profile.id);
      emit("notify", t("已删除聚合分组「{name}」", { name: action.profile.name }), "ok");
      await load();
    }
    pendingAction.value = null;
  } catch (err) {
    emit(
      "notify",
      t("{action}失败：{reason}", {
        action: action.kind === "reset" ? t("重置链接") : t("删除分组"),
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    confirming.value = false;
  }
}

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('正在加载聚合分组...')" />
    <template v-else>
      <section class="st-card flex flex-wrap items-start justify-between gap-3 p-4">
        <div class="st-card-head-main items-start">
          <span class="st-head-icon st-head-icon--violet"><Layers class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("聚合分组") }}</h2>
            <p class="st-card-meta">
              {{ t("把多个订阅源组合成分组，自动过滤、重名去重并按地区分组，生成只给维护者使用的 Clash / Mihomo 订阅链接（公开端口") }} <code class="st-code">/agg/&lt;token&gt;</code>{{ t("），不会显示在公开页。") }}
            </p>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton :disabled="refreshing" variant="quiet" size="sm" @click="reload">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshing }" />
            {{ t("刷新") }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建聚合分组") }}
          </UiButton>
        </div>
      </section>

      <section v-if="!publicAggregationEnabled" class="st-service-banner" role="status">
        <div class="st-service-banner-main">
          <span class="st-head-icon st-head-icon--amber"><CircleAlert class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h3 class="st-service-banner-title">{{ t("聚合订阅已关闭") }}</h3>
            <p class="st-service-banner-desc">
              {{ t("所有 /agg/<token> 公开链接（包括已启用的分组）均返回 404；订阅源、分组配置与访问统计仍会保留，后台可继续管理。") }}
            </p>
          </div>
        </div>
        <UiButton variant="quiet" size="sm" @click="emit('openPublicSettings', 'services')">
          {{ t("查看公开服务配置") }}
        </UiButton>
      </section>

      <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--violet"><Layers class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("聚合分组") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.total }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--green"><CheckCircle2 class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("已启用") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.enabled }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--teal"><Link2 class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("输出节点") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.nodes }}</p>
          </div>
        </div>
        <div class="st-card flex items-center gap-3 p-3.5">
          <span class="st-head-icon st-head-icon--blue"><RefreshCw class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("累计拉取") }}</p>
            <p class="mono text-[18px] font-semibold leading-tight text-ink">{{ summary.access }}</p>
          </div>
        </div>
      </div>

      <div v-if="loading && profiles.length === 0" class="st-card p-6 text-center text-xs text-ink-3">
        {{ t("正在读取聚合分组...") }}
      </div>
      <div v-else-if="profiles.length === 0" class="st-card">
        <EmptyState
          :icon="Layers"
          :title="t('还没有聚合分组')"
          :description="t('在「订阅源」添加机场订阅后，新建分组并选择要合并的订阅源即可生成私有订阅链接。')"
        >
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("新建聚合分组") }}
          </UiButton>
        </EmptyState>
      </div>

      <div v-else class="st-auto-grid">
        <article
          v-for="profile in profiles"
          :key="profile.id"
          class="st-card flex flex-col p-4"
          :class="{ 'opacity-75': !profile.enabled }"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex min-w-0 items-start gap-2.5">
              <span class="st-head-icon mt-0.5" :class="profile.enabled ? 'st-head-icon--violet' : 'st-head-icon--amber'">
                <Layers class="h-3.5 w-3.5" />
              </span>
              <div class="min-w-0">
                <h3 class="break-words font-display text-[0.98rem] font-semibold text-ink">{{ profile.name }}</h3>
                <p v-if="profile.description" class="mt-0.5 line-clamp-2 text-[11.5px] leading-relaxed text-ink-3">
                  {{ profile.description }}
                </p>
                <p v-else class="mt-0.5 text-[11.5px] text-ink-3">{{ t("未填写说明") }}</p>
              </div>
            </div>
            <el-tag class="st-pill st-pill--dot shrink-0" :class="profile.enabled ? 'st-pill--ok' : ''">
              {{ profile.enabled ? t("启用中") : t("已停用") }}
            </el-tag>
          </div>

          <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
            <el-tag v-for="name in sourceNames(profile)" :key="name" class="st-pill">{{ name }}</el-tag>
            <el-tag v-if="sourceMissingCount(profile) > 0" class="st-pill st-pill--warn">{{ t("缺失 {count} 个源", { count: sourceMissingCount(profile) }) }}</el-tag>
            <span v-if="profile.sourceIds.length === 0" class="text-[11px] text-warn">{{ t("尚未选择订阅源") }}</span>
          </div>

          <div class="mt-3 flex flex-wrap items-center gap-1.5 rounded-field border border-line bg-soft px-3 py-2.5 text-[11.5px]">
            <span class="font-medium text-ink">{{ t("节点 {count}", { count: profile.nodeCount }) }}</span>
            <template v-if="profile.regionGroups">
              <span
                v-for="group in profile.groups"
                :key="group.name"
                class="rounded-full border border-line bg-surface px-2 py-0.5 text-[10.5px] leading-4 text-ink-2"
              >
                {{ group.name }} · {{ group.count }}
              </span>
              <span v-if="profile.groups.length === 0" class="text-[11px] text-ink-3">{{ t("暂无地区分组") }}</span>
            </template>
            <span v-else class="text-[11px] text-ink-3">{{ t("未启用地区分组") }}</span>
          </div>

          <div class="mt-2.5 min-w-0">
            <p class="text-[11px] text-ink-3">{{ t("订阅链接") }}</p>
            <div class="mt-1 flex items-start gap-2 rounded-field border border-line bg-surface px-2.5 py-2">
              <code class="mono min-w-0 flex-1 break-all text-[11.5px] leading-relaxed text-ink">{{ profile.link }}</code>
              <UiButton
                variant="ghost"
                size="sm"
                class="st-copy-compact shrink-0"
                :class="{ 'is-copied': isCopied(copyKey(profile)) }"
                :title="isCopied(copyKey(profile)) ? t('已复制订阅路径') : t('复制订阅路径')"
                :aria-label="isCopied(copyKey(profile)) ? t('已复制订阅路径') : t('复制订阅路径')"
                @click="copyLink(profile)"
              >
                <Check v-if="isCopied(copyKey(profile))" class="h-3.5 w-3.5" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied(copyKey(profile)) ? t("已复制") : t("复制") }}
              </UiButton>
            </div>
            <p class="mt-1.5 text-[11px] leading-relaxed text-ink-3">
              {{ t("客户端订阅链接为：公开访问地址 + 上述路径；格式固定为 Clash / Mihomo YAML。") }}
            </p>
          </div>

          <p class="mt-2 text-[11px] text-ink-3">
            <template v-if="profile.lastAccessAt">
              {{ t("已拉取 {count} 次 · 最近 {time}", { count: profile.accessCount, time: formatFullTime(profile.lastAccessAt) }) }}
            </template>
            <template v-else>{{ t("尚未被客户端拉取") }}</template>
          </p>

          <div class="mt-auto flex flex-wrap items-center gap-1.5 pt-3">
            <UiButton variant="quiet" size="sm" @click="openEdit(profile)">
              <Pencil class="h-3 w-3" />
              {{ t("编辑") }}
            </UiButton>
            <UiButton variant="ghost" size="sm" @click="pendingAction = { kind: 'reset', profile }">
              <RotateCcw class="h-3 w-3" />
              {{ t("重置链接") }}
            </UiButton>
            <UiButton
              variant="ghost"
              size="sm"
              class="ml-auto text-danger hover:text-danger"
              @click="pendingAction = { kind: 'delete', profile }"
            >
              <Trash2 class="h-3 w-3" />
              {{ t("删除") }}
            </UiButton>
          </div>
        </article>
      </div>
    </template>

    <UiDialog
      :open="formOpen"
      :title="editing ? t('编辑聚合分组') : t('新建聚合分组')"
      :description="t('选择订阅源并设置过滤规则，生成私有 Clash / Mihomo 订阅链接')"
      size="lg"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-profile-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label st-label--required">{{ t("分组名称") }}</label>
          <el-input v-model="form.name" maxlength="60" :placeholder="t('例如 主力日常 / 香港日本精选')" />
        </div>
        <div>
          <label class="st-label">{{ t("说明（可选）") }}</label>
          <el-input v-model="form.description" maxlength="200" :placeholder="t('记录这个分组给谁用、包含哪些机场')" />
        </div>

        <div>
          <div class="mb-1.5 flex flex-wrap items-center justify-between gap-2">
            <span class="st-label !mb-0">{{ t("订阅源") }}</span>
            <div class="flex items-center gap-1.5">
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" @click="selectAllSources">{{ t("全选") }}</UiButton>
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" @click="clearSources">{{ t("清空") }}</UiButton>
            </div>
          </div>
          <p v-if="sources.length === 0" class="rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-3">
            {{ t("还没有订阅源，请先到「订阅源」页添加。") }}
          </p>
          <div v-else class="st-scroll-stable grid max-h-56 grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2">
            <label
              v-for="source in sources"
              :key="source.id"
              class="flex cursor-pointer items-start gap-2 rounded-field border px-3 py-2 text-xs transition-colors"
              :class="form.sourceIds.includes(source.id) ? 'border-brand-line bg-brand-soft' : 'border-line bg-soft'"
            >
              <input
                v-model="form.sourceIds"
                type="checkbox"
                :value="source.id"
                class="mt-0.5 h-4 w-4 shrink-0 accent-[var(--st-brand)]"
              />
              <span class="min-w-0 flex-1">
                <span class="block truncate font-medium text-ink">{{ source.name }}</span>
                <span class="mt-0.5 block text-[11px] text-ink-3">
                  {{ t("{count} 节点 · {status}", { count: source.nodeCount, status: source.enabled ? source.format || t("待抓取") : t("已停用") }) }}
                </span>
              </span>
            </label>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("包含节点（可选）") }}</label>
            <el-input
              v-model="form.includeKeywords"
              type="textarea"
              :rows="2"
              :placeholder="t('例如 香港|日本')"
              spellcheck="false"
            />
            <p class="st-hint">{{ t("按节点名称包含匹配，不区分大小写；多个关键词用") }} <code>|</code> {{ t("或换行分隔，留空保留全部。") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("排除节点（可选）") }}</label>
            <el-input
              v-model="form.excludeKeywords"
              type="textarea"
              :rows="2"
              :placeholder="t('例如 官网|测试|过期')"
              spellcheck="false"
            />
            <p class="st-hint">{{ t("排除不需要的节点；会自动过滤剩余流量、到期时间等说明节点，重名节点自动追加序号。") }}</p>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div>
              <p class="text-xs font-medium text-ink">{{ t("自动地区分组") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("按节点名称生成香港 / 日本 / 新加坡等 Clash 策略组。") }}</p>
            </div>
            <UiSwitch v-model="form.regionGroups" :label="t('自动地区分组')" />
          </div>
          <div class="flex items-center justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
            <div>
              <p class="text-xs font-medium text-ink">{{ t("启用分组") }}</p>
              <p class="st-hint !mb-0 !mt-0.5">{{ t("停用后订阅链接返回 404，订阅源不会被影响。") }}</p>
            </div>
            <UiSwitch v-model="form.enabled" :label="t('启用分组')" />
          </div>
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("取消") }}</UiButton>
        <UiButton type="submit" form="agg-profile-form" variant="primary" size="sm" :loading="saving">
          {{ saving ? t("保存中...") : editing ? t("保存修改") : t("创建分组") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingAction !== null"
      :title="pendingTitle"
      :message="pendingMessage"
      :confirm-label="pendingConfirmLabel"
      :loading="confirming"
      @update:open="(value) => !value && (pendingAction = null)"
      @confirm="runPendingAction"
    />
  </div>
</template>
