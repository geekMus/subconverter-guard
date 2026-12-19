<script setup lang="ts">
import type { BackendListResponse, ConvertTestResponse } from "@shared/types";
import { FlaskConical, Play } from "lucide-vue-next";
import { computed, reactive, ref } from "vue";
import { api } from "../api";
import UiButton from "./ui/UiButton.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const TARGET_OPTIONS = [
  { value: "clash", label: "clash" },
  { value: "clashr", label: "clashr" },
  { value: "surge", label: "surge" },
  { value: "v2ray", label: "v2ray" },
  { value: "singbox", label: "singbox" },
  { value: "quan", label: "quan" },
  { value: "mixed", label: "mixed" },
];

const testForm = reactive({
  url: "",
  target: "clash",
  config: "",
  backendId: "0",
});
const testLoading = ref(false);
const testResult = ref<ConvertTestResponse | null>(null);
const testError = ref("");

const backendOptions = computed(() => [
  { value: "0", label: "自动选择" },
  ...(props.pool?.items ?? []).map((b) => ({ value: String(b.id), label: b.name })),
]);

function outcomeLabel(outcome: string): string {
  const map: Record<string, string> = {
    success: "成功",
    client_error: "请求有误",
    http_5xx: "后端异常",
    rate_limited: "后端请求过多",
    timeout: "超时",
    connect_error: "连接失败",
    body_error: "返回内容读取失败",
  };
  return map[outcome] ?? outcome;
}

function outcomeTone(outcome: string): string {
  if (outcome === "success") return "st-pill--ok";
  if (outcome === "client_error") return "";
  if (outcome === "rate_limited") return "st-pill--warn";
  return "st-pill--danger";
}

async function runConvertTest() {
  if (!testForm.url.trim()) {
    testError.value = "请输入要测试的订阅地址";
    testResult.value = null;
    return;
  }
  testLoading.value = true;
  testError.value = "";
  try {
    testResult.value = await api.convertTest({
      url: testForm.url.trim(),
      target: testForm.target,
      config: testForm.config.trim() || undefined,
      backendId: testForm.backendId === "0" ? null : Number(testForm.backendId),
    });
  } catch (err) {
    testResult.value = null;
    testError.value = err instanceof Error ? err.message : "测试失败";
    emit("notify", `测试失败：${testError.value}`, "err");
  } finally {
    testLoading.value = false;
  }
}
</script>

<template>
  <div class="st-page">
    <div class="st-card st-toolbar-card">
      <p class="st-page-note">
        测试订阅转换结果、耗时和自动切换；不写入日志，不受黑名单和频率限制影响
      </p>
    </div>

    <section class="st-card p-5 sm:p-6">
      <div class="flex items-start gap-3">
        <div
          class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-soft text-brand-text"
        >
          <FlaskConical class="h-4 w-4" />
        </div>
        <div>
          <h3 class="font-display text-[0.95rem] font-semibold text-ink">发起转换测试</h3>
          <p class="mt-0.5 text-xs leading-relaxed text-ink-3">
            填写订阅地址与转换格式，可指定后端节点，查看每次尝试过程和返回内容预览
          </p>
        </div>
      </div>

      <form
        class="mt-5 grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2 lg:grid-cols-12"
        @submit.prevent="runConvertTest"
      >
        <div class="sm:col-span-2 lg:col-span-5">
          <label class="st-label">订阅地址</label>
          <input
            v-model="testForm.url"
            type="url"
            placeholder="https://airport.example.com/api/v1/subscribe?token=..."
            class="field mono"
          />
        </div>
        <div class="lg:col-span-2">
          <label class="st-label">转换格式</label>
          <UiSelect v-model="testForm.target" :options="TARGET_OPTIONS" aria-label="转换格式" />
        </div>
        <div class="sm:col-span-2 lg:col-span-3">
          <label class="st-label">远程配置（可选）</label>
          <input
            v-model="testForm.config"
            type="url"
            placeholder="https://example.com/config.ini"
            class="field mono"
          />
        </div>
        <div class="lg:col-span-2">
          <label class="st-label">指定节点</label>
          <UiSelect v-model="testForm.backendId" :options="backendOptions" aria-label="指定节点" />
        </div>
        <div class="flex items-center justify-end gap-2 sm:col-span-2 lg:col-span-12">
          <UiButton type="submit" :disabled="testLoading" variant="primary">
            <Play class="h-4 w-4" />
            {{ testLoading ? "测试中..." : "开始测试转换" }}
          </UiButton>
        </div>
      </form>

      <p v-if="testError" class="mt-4 rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">
        {{ testError }}
      </p>

      <div v-if="testResult" class="mt-4 space-y-3 rounded-card border border-line bg-soft p-4 text-xs">
        <div class="flex flex-wrap items-center gap-2">
          <span class="st-pill st-pill--dot" :class="testResult.ok ? 'st-pill--ok' : 'st-pill--danger'">
            {{ testResult.ok ? "转换成功" : "转换失败" }}
          </span>
          <span class="st-pill">状态码 <span class="mono text-ink">{{ testResult.status }}</span></span>
          <span class="st-pill">耗时 <span class="mono text-ink">{{ testResult.latencyMs }} ms</span></span>
          <span v-if="testResult.backendName" class="st-pill">
            节点 <span class="text-ink">{{ testResult.backendName }}</span>
          </span>
          <span class="st-pill">返回大小 <span class="mono text-ink">{{ testResult.bodyBytes }} B</span></span>
        </div>

        <div v-if="testResult.attempts.length > 0" class="space-y-1.5">
          <div class="st-rule-title">尝试过程</div>
          <div
            v-for="(attempt, idx) in testResult.attempts"
            :key="idx"
            class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-surface px-3 py-2"
          >
            <span class="mono text-[10px] text-ink-3">#{{ idx + 1 }}</span>
            <span class="text-ink">{{ attempt.backendName }}</span>
            <span class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
              {{ outcomeLabel(attempt.outcome) }}
            </span>
            <span v-if="attempt.status" class="mono text-ink-2">{{ attempt.status }}</span>
            <span class="mono text-ink-3">{{ attempt.latencyMs }} ms</span>
            <span v-if="attempt.error" class="min-w-0 flex-1 truncate text-[11px] text-danger" :title="attempt.error">
              {{ attempt.error }}
            </span>
          </div>
        </div>

        <div>
          <div class="st-rule-title mb-2">返回内容预览（前 2 KB）</div>
          <pre
            class="st-code-block max-h-64 overflow-auto !bg-surface text-[11px] leading-relaxed whitespace-pre-wrap"
          >{{ testResult.preview || "(没有返回内容)" }}</pre>
        </div>
      </div>
    </section>
  </div>
</template>
