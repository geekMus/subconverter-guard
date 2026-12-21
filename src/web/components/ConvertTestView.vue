<script setup lang="ts">
import type { BackendListResponse, ConvertTestResponse } from "@shared/types";
import { FlaskConical, Play, RotateCcw, Server } from "lucide-vue-next";
import { computed, reactive, ref } from "vue";
import { api } from "../api";
import { formatBytes } from "../format";
import EmptyState from "./ui/EmptyState.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiButton from "./ui/UiButton.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
  loading?: boolean;
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openBackends: [];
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

const backends = computed(() => props.pool?.items ?? []);
const hasBackends = computed(() => backends.value.length > 0);
const backendOptions = computed(() => [
  { value: "0", label: "自动选择（按后端池策略）" },
  ...backends.value.map((b) => ({ value: String(b.id), label: b.name })),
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

function resetForm() {
  testForm.url = "";
  testForm.config = "";
  testResult.value = null;
  testError.value = "";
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
  <div class="st-page st-convert-page">
    <UiPageLoading v-if="!pool && loading" label="正在检查后端配置..." />
    <section v-else-if="!hasBackends" class="st-card st-zone-card st-zone-card--amber">
      <EmptyState
        :icon="Server"
        title="尚未配置后端"
        description="请先在「后端」页添加节点，或前往「转换器」页安装转换器后再进行转换测试。"
      >
        <template #action>
          <UiButton class="mt-2" variant="primary" size="sm" @click="emit('openBackends')">
            <Server class="h-3.5 w-3.5" />
            前往后端配置
          </UiButton>
        </template>
      </EmptyState>
    </section>

    <template v-else>
      <section class="st-card st-zone-card st-zone-card--blue">
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span class="st-head-icon st-head-icon--blue"><FlaskConical class="h-3.5 w-3.5" /></span>
            <div class="min-w-0">
              <h2 class="st-card-title">转换测试</h2>
              <p class="st-card-meta">从当前后端池挑选节点执行一次真实转换测试，不影响线上转换入口</p>
            </div>
          </div>
          <span class="st-pill">可用后端 {{ backends.length }}</span>
        </header>

        <form class="st-convert-form" @submit.prevent="runConvertTest">
          <section class="st-form-section st-form-section--blue">
            <header class="st-form-section-head">
              <span class="st-form-section-icon"><FlaskConical class="h-3.5 w-3.5" /></span>
              <div class="st-form-section-copy">
                <h3 class="st-form-section-title">测试目标</h3>
                <p class="st-form-section-desc">填写订阅地址，选择转换格式与指定后端节点</p>
              </div>
            </header>
            <div class="st-form-section-body">
              <div>
                <label for="convert-test-url" class="st-label">订阅地址</label>
                <el-input
                  id="convert-test-url"
                  v-model="testForm.url"
                  class="mono"
                  placeholder="https://airport.example.com/api/v1/subscribe?token=..."
                />
              </div>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div>
                  <label class="st-label">转换格式</label>
                  <UiSelect v-model="testForm.target" :options="TARGET_OPTIONS" aria-label="转换格式" />
                </div>
                <div>
                  <label class="st-label">指定节点</label>
                  <UiSelect v-model="testForm.backendId" :options="backendOptions" aria-label="指定节点" />
                </div>
              </div>
            </div>
          </section>

          <section class="st-form-section st-form-section--violet">
            <header class="st-form-section-head">
              <span class="st-form-section-icon"><Server class="h-3.5 w-3.5" /></span>
              <div class="st-form-section-copy">
                <h3 class="st-form-section-title">远程配置（可选）</h3>
                <p class="st-form-section-desc">可选：随测试请求附带外部配置文件地址；留空则使用后端的默认配置</p>
              </div>
            </header>
            <div class="st-form-section-body">
              <div>
                <label for="convert-test-config" class="st-label">配置地址</label>
                <el-input
                  id="convert-test-config"
                  v-model="testForm.config"
                  class="mono"
                  placeholder="https://example.com/config.ini"
                />
              </div>
            </div>
          </section>

          <div class="st-convert-actions">
            <UiButton type="button" variant="quiet" :disabled="testLoading" @click="resetForm">
              <RotateCcw class="h-3.5 w-3.5" />
              重置
            </UiButton>
            <UiButton type="submit" variant="primary" :loading="testLoading">
              <Play v-if="!testLoading" class="h-4 w-4" />
              {{ testLoading ? "测试中..." : "开始测试转换" }}
            </UiButton>
          </div>
        </form>
      </section>

      <p
        v-if="testError"
        class="rounded-field border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger"
      >
        {{ testError }}
      </p>

      <section
        v-if="testResult"
        class="st-card st-zone-card"
        :class="testResult.ok ? 'st-zone-card--green' : 'st-zone-card--rose'"
      >
        <header class="st-card-head">
          <div class="st-card-head-main">
            <span
              class="st-head-icon"
              :class="testResult.ok ? 'st-head-icon--green' : 'st-head-icon--rose'"
            >
              <FlaskConical class="h-3.5 w-3.5" />
            </span>
            <div class="min-w-0">
              <h2 class="st-card-title">测试结果</h2>
              <p class="st-card-meta">
                {{ testResult.ok ? "转换请求成功返回" : "转换请求失败，请查看下方尝试过程" }}
              </p>
            </div>
          </div>
          <el-tag class="st-pill st-pill--dot" :class="testResult.ok ? 'st-pill--ok' : 'st-pill--danger'">
            {{ testResult.ok ? "转换成功" : "转换失败" }}
          </el-tag>
        </header>

        <div class="st-convert-result-body">
          <dl class="st-convert-stats">
            <div>
              <dt>状态码</dt>
              <dd class="mono">{{ testResult.status }}</dd>
            </div>
            <div>
              <dt>耗时</dt>
              <dd class="mono">{{ testResult.latencyMs }} ms</dd>
            </div>
            <div>
              <dt>返回大小</dt>
              <dd class="mono">{{ formatBytes(testResult.bodyBytes) }}</dd>
            </div>
            <div>
              <dt>命中节点</dt>
              <dd>{{ testResult.backendName || "—" }}</dd>
            </div>
          </dl>

          <div v-if="testResult.attempts.length > 0">
            <h3 class="st-convert-subtitle">尝试过程</h3>
            <div class="space-y-1.5">
              <div
                v-for="(attempt, idx) in testResult.attempts"
                :key="idx"
                class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-soft px-3 py-2"
              >
                <span class="mono text-[10px] text-ink-3">#{{ idx + 1 }}</span>
                <span class="text-xs text-ink">{{ attempt.backendName }}</span>
                <span class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
                  {{ outcomeLabel(attempt.outcome) }}
                </span>
                <span v-if="attempt.status" class="mono text-xs text-ink-2">{{ attempt.status }}</span>
                <span class="mono text-xs text-ink-3">{{ attempt.latencyMs }} ms</span>
                <span
                  v-if="attempt.error"
                  class="min-w-0 flex-1 truncate text-[11px] text-danger"
                  :title="attempt.error"
                >
                  {{ attempt.error }}
                </span>
              </div>
            </div>
          </div>

          <div>
            <h3 class="st-convert-subtitle">返回内容预览（前 2 KB）</h3>
            <UiScrollArea
              as="pre"
              axis="both"
              class="st-code-block max-h-64 whitespace-pre-wrap !bg-soft text-[11px] leading-relaxed"
            >{{ testResult.preview || "(没有返回内容)" }}</UiScrollArea>
          </div>
        </div>
      </section>
    </template>
  </div>
</template>
