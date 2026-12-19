<script setup lang="ts">
import type { BackendStatus, RuntimeSettings } from "@shared/types";
import { Save } from "lucide-vue-next";
import { onMounted, reactive, ref } from "vue";
import { api } from "../api";

defineProps<{
  backend: BackendStatus | null;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const form = reactive<RuntimeSettings>({
  rateLimitEnabled: true,
  rateLimitMax: 60,
  rateLimitWindowSec: 60,
  autoBanEnabled: false,
  autoBanThreshold: 120,
  autoBanDurationMin: 60,
  logRetentionDays: 30,
  subIdParams: ["id", "sub_id", "subid", "token", "sub", "key", "subscribe"],
  subIdRegex: "",
});

const subIdParamsText = ref("");
const saving = ref(false);

async function load() {
  try {
    const s = await api.getSettings();
    Object.assign(form, s);
    subIdParamsText.value = s.subIdParams.join(", ");
  } catch (err) {
    emit("notify", `加载设置失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  }
}

async function save() {
  saving.value = true;
  try {
    const payload: RuntimeSettings = {
      ...form,
      subIdParams: subIdParamsText.value
        .split(",")
        .map((x) => x.trim())
        .filter(Boolean),
    };
    const saved = await api.saveSettings(payload);
    Object.assign(form, saved);
    subIdParamsText.value = saved.subIdParams.join(", ");
    emit("notify", "设置已保存并立即生效", "ok");
  } catch (err) {
    emit("notify", `保存失败：${err instanceof Error ? err.message : "unknown"}`, "err");
  } finally {
    saving.value = false;
  }
}

onMounted(() => {
  load();
});
</script>

<template>
  <div class="max-w-3xl space-y-5">
    <div>
      <h2 class="text-main text-lg font-semibold tracking-tight">防护与提取设置</h2>
      <p class="text-dim text-xs">调整频率限制、自动封禁阈值、日志保留周期与订阅 ID 提取规则</p>
    </div>

    <form class="space-y-4" @submit.prevent="save">
      <!-- Rate Limit -->
      <div class="panel space-y-4 rounded-xl p-5">
        <div class="flex items-center justify-between">
          <div>
            <h3 class="text-main text-sm font-semibold">频率限制与自动封禁</h3>
            <p class="text-dim text-xs">按客户端 IP 滑动窗口统计，超限直接返回 429</p>
          </div>
          <label class="inline-flex cursor-pointer items-center gap-2 text-xs">
            <input v-model="form.rateLimitEnabled" type="checkbox" class="h-4 w-4 accent-sky-600" />
            <span class="text-sub">启用限流</span>
          </label>
        </div>

        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div>
            <label class="text-sub mb-1 block text-xs">窗口秒数</label>
            <input
              v-model.number="form.rateLimitWindowSec"
              type="number"
              min="1"
              max="3600"
              class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
            />
          </div>
          <div>
            <label class="text-sub mb-1 block text-xs">单 IP 最大请求数</label>
            <input
              v-model.number="form.rateLimitMax"
              type="number"
              min="1"
              max="100000"
              class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
            />
          </div>
        </div>

        <div class="border-t border-line pt-4">
          <div class="flex items-center justify-between">
            <div>
              <h4 class="text-main text-xs font-semibold">超限自动拉黑 IP</h4>
              <p class="text-dim text-xs">连续触发限流达到阈值后自动加入临时黑名单</p>
            </div>
            <label class="inline-flex cursor-pointer items-center gap-2 text-xs">
              <input v-model="form.autoBanEnabled" type="checkbox" class="h-4 w-4 accent-rose-600" />
              <span class="text-sub">启用自动封禁</span>
            </label>
          </div>

          <div class="mt-3 grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div>
              <label class="text-sub mb-1 block text-xs">自动封禁阈值</label>
              <input
                v-model.number="form.autoBanThreshold"
                type="number"
                min="5"
                max="100000"
                class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
              />
            </div>
            <div>
              <label class="text-sub mb-1 block text-xs">封禁时长（分钟）</label>
              <input
                v-model.number="form.autoBanDurationMin"
                type="number"
                min="1"
                class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
              />
            </div>
          </div>
        </div>
      </div>

      <!-- Subscription ID Extraction -->
      <div class="panel space-y-4 rounded-xl p-5">
        <div>
          <h3 class="text-main text-sm font-semibold">订阅 ID 提取规则</h3>
          <p class="text-dim text-xs">从请求参数与上游订阅 URL 中提取标识，方便检索和按订阅封禁</p>
        </div>

        <div>
          <label class="text-sub mb-1 block text-xs">提取参数名（英文逗号分隔）</label>
          <input
            v-model="subIdParamsText"
            type="text"
            placeholder="id, sub_id, token, sub, key"
            class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
          />
        </div>

        <div>
          <label class="text-sub mb-1 block text-xs">自定义正则（可选，优先取第一个捕获组）</label>
          <input
            v-model="form.subIdRegex"
            type="text"
            placeholder="例如 /client/subscribe/([A-Za-z0-9]+)"
            class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
          />
        </div>
      </div>

      <!-- Storage -->
      <div class="panel space-y-3 rounded-xl p-5">
        <h3 class="text-main text-sm font-semibold">日志保留策略</h3>
        <div class="max-w-xs">
          <label class="text-sub mb-1 block text-xs">自动保留天数</label>
          <input
            v-model.number="form.logRetentionDays"
            type="number"
            min="1"
            max="3650"
            class="subtle-bg mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-sky-500"
          />
        </div>
        <p class="text-dim text-xs">后台每小时自动清理过期日志、已过期黑名单规则及失效登录会话。</p>
      </div>

      <!-- Backend summary -->
      <div v-if="backend" class="panel rounded-xl p-5 text-xs">
        <h3 class="text-main mb-2 text-sm font-semibold">上游后端信息</h3>
        <div class="space-y-1.5">
          <div class="flex justify-between gap-2">
            <span class="text-dim">上游地址（环境变量 UPSTREAM_URL）</span>
            <span class="mono text-main">{{ backend.upstreamUrl }}</span>
          </div>
          <div class="flex justify-between gap-2">
            <span class="text-dim">后端 Token（环境变量 UPSTREAM_TOKEN）</span>
            <span class="text-main">{{ backend.hasUpstreamToken ? "已配置（仅服务端持有）" : "未配置" }}</span>
          </div>
        </div>
      </div>

      <div class="flex justify-end">
        <button
          type="submit"
          :disabled="saving"
          class="inline-flex items-center gap-1.5 rounded-lg bg-sky-600 px-5 py-2 text-sm font-medium text-white transition hover:bg-sky-500 disabled:opacity-50"
        >
          <Save class="h-4 w-4" />
          {{ saving ? "保存中..." : "保存设置" }}
        </button>
      </div>
    </form>
  </div>
</template>
