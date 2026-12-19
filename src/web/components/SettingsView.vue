<script setup lang="ts">
import type { BackendStatus, RuntimeSettings } from "@shared/types";
import { Braces, Database, Save, Server, ShieldAlert, Zap } from "lucide-vue-next";
import { onMounted, reactive, ref } from "vue";
import { api } from "../api";
import UiSwitch from "./ui/UiSwitch.vue";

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
  <div class="space-y-4">
    <div>
      <p class="st-eyebrow">Settings</p>
      <h2
        class="mt-1.5 font-display text-[1.55rem] leading-tight font-semibold tracking-[-0.03em] text-ink"
      >
        防护与提取设置
      </h2>
      <p class="mt-1 text-[0.82rem] text-ink-3">
        调整频率限制、自动封禁阈值、日志保留周期与订阅 ID 提取规则
      </p>
    </div>

    <form class="max-w-3xl space-y-3.5" @submit.prevent="save">
      <!-- Rate limit -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
            >
              <Zap class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">频率限制</h3>
              <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
                按客户端 IP 滑动窗口统计，超限直接返回 429
              </p>
            </div>
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11px] text-ink-3 sm:inline">
              {{ form.rateLimitEnabled ? "已启用" : "已关闭" }}
            </span>
            <UiSwitch v-model="form.rateLimitEnabled" label="启用限流" />
          </div>
        </div>

        <div class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2">
          <div>
            <label class="st-label">窗口秒数</label>
            <input
              v-model.number="form.rateLimitWindowSec"
              type="number"
              min="1"
              max="3600"
              :disabled="!form.rateLimitEnabled"
              class="field mono"
            />
            <p class="st-hint">统计窗口长度，范围 1–3600 秒</p>
          </div>
          <div>
            <label class="st-label">单 IP 最大请求数</label>
            <input
              v-model.number="form.rateLimitMax"
              type="number"
              min="1"
              max="100000"
              :disabled="!form.rateLimitEnabled"
              class="field mono"
            />
            <p class="st-hint">窗口内超过该阈值的请求将被限流</p>
          </div>
        </div>
      </section>

      <!-- Auto ban -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start justify-between gap-4">
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-danger-soft text-danger"
            >
              <ShieldAlert class="h-4 w-4" />
            </div>
            <div>
              <h3 class="font-display text-[0.95rem] font-semibold text-ink">超限自动封禁</h3>
              <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
                连续触发限流达到阈值后，自动写入临时 IP 黑名单
              </p>
            </div>
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11px] text-ink-3 sm:inline">
              {{ form.autoBanEnabled ? "已启用" : "已关闭" }}
            </span>
            <UiSwitch
              v-model="form.autoBanEnabled"
              :disabled="!form.rateLimitEnabled"
              label="启用自动封禁"
            />
          </div>
        </div>

        <div class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2">
          <div>
            <label class="st-label">自动封禁阈值</label>
            <input
              v-model.number="form.autoBanThreshold"
              type="number"
              min="5"
              max="100000"
              :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
              class="field mono"
            />
            <p class="st-hint">累计触发次数达到该值后自动封禁，范围 5–100000</p>
          </div>
          <div>
            <label class="st-label">封禁时长（分钟）</label>
            <input
              v-model.number="form.autoBanDurationMin"
              type="number"
              min="1"
              :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
              class="field mono"
            />
            <p class="st-hint">到期后自动解除封禁</p>
          </div>
        </div>
      </section>

      <!-- Subscription ID extraction -->
      <section class="st-card space-y-4 p-5 sm:p-6">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Braces class="h-4 w-4" />
          </div>
          <div>
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">订阅 ID 提取规则</h3>
            <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
              从请求参数与上游订阅 URL 中提取标识，便于检索和按订阅封禁
            </p>
          </div>
        </div>

        <div class="space-y-4 border-t border-line pt-5">
          <div>
            <label class="st-label">提取参数名（英文逗号分隔）</label>
            <input
              v-model="subIdParamsText"
              type="text"
              placeholder="id, sub_id, token, sub, key"
              class="field mono"
            />
          </div>
          <div>
            <label class="st-label">自定义正则（可选，优先取第一个捕获组）</label>
            <input
              v-model="form.subIdRegex"
              type="text"
              placeholder="例如 /client/subscribe/([A-Za-z0-9]+)"
              class="field mono"
            />
            <p class="st-hint">留空时仅按上方参数名与内置短路径规则提取</p>
          </div>
        </div>
      </section>

      <!-- Log retention -->
      <section class="st-card p-5 sm:p-6">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Database class="h-4 w-4" />
          </div>
          <div class="flex-1">
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">日志保留策略</h3>
            <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
              后台每小时自动清理过期日志、已过期黑名单规则及失效登录会话
            </p>
            <div class="mt-4 max-w-xs border-t border-line pt-4">
              <label class="st-label">自动保留天数</label>
              <input
                v-model.number="form.logRetentionDays"
                type="number"
                min="1"
                max="3650"
                class="field mono"
              />
              <p class="st-hint">范围 1–3650 天，默认 30 天</p>
            </div>
          </div>
        </div>
      </section>

      <!-- Backend info -->
      <section v-if="backend" class="st-card space-y-3 p-5 text-xs sm:p-6">
        <div class="flex items-start gap-3">
          <div
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line bg-soft text-ink-2"
          >
            <Server class="h-4 w-4" />
          </div>
          <div class="flex-1">
            <h3 class="font-display text-[0.95rem] font-semibold text-ink">上游后端信息</h3>
            <div class="mt-4 space-y-2.5 border-t border-line pt-4">
              <div class="flex items-center justify-between gap-4">
                <span class="text-ink-3">上游地址（环境变量 UPSTREAM_URL）</span>
                <span class="mono text-right text-[0.74rem] break-all text-ink">
                  {{ backend.upstreamUrl }}
                </span>
              </div>
              <div class="flex items-center justify-between gap-4">
                <span class="text-ink-3">后端 Token（环境变量 UPSTREAM_TOKEN）</span>
                <span class="text-ink">
                  {{ backend.hasUpstreamToken ? "已配置（仅服务端持有）" : "未配置" }}
                </span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <div class="flex items-center justify-between gap-3 pt-1">
        <p class="text-[11px] text-ink-3">保存后立即生效，无需重启服务</p>
        <button type="submit" class="st-btn st-btn--primary" :disabled="saving">
          <Save class="h-4 w-4" />
          {{ saving ? "保存中..." : "保存设置" }}
        </button>
      </div>
    </form>
  </div>
</template>
