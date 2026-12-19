<script setup lang="ts">
import { Eye, EyeOff, Lock, Moon, ShieldCheck, Sun } from "lucide-vue-next";
import { ref } from "vue";
import { api, ApiError } from "../api";

defineProps<{
  isDark: boolean;
}>();

const emit = defineEmits<{
  authenticated: [];
  toggleTheme: [];
}>();

const token = ref("");
const showToken = ref(false);
const loading = ref(false);
const error = ref("");

async function submit() {
  if (!token.value.trim()) {
    error.value = "请输入管理密码";
    return;
  }
  loading.value = true;
  error.value = "";
  try {
    await api.login(token.value.trim());
    emit("authenticated");
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : "登录失败，请重试";
  } finally {
    loading.value = false;
  }
}
</script>

<template>
  <div class="st-root flex min-h-screen flex-col px-4 py-5 sm:px-6">
    <div class="relative z-10 flex items-center justify-end">
      <button
        type="button"
        class="st-icon-btn"
        :title="isDark ? '切换浅色' : '切换深色'"
        :aria-label="isDark ? '切换浅色' : '切换深色'"
        @click="emit('toggleTheme')"
      >
        <Sun v-if="isDark" class="h-4 w-4" />
        <Moon v-else class="h-4 w-4" />
      </button>
    </div>

    <div class="relative z-10 flex flex-1 items-center justify-center pb-14">
      <div class="w-full max-w-[400px]">
        <div class="mb-7 flex flex-col items-center text-center">
          <div
            class="flex h-14 w-14 items-center justify-center rounded-[18px] bg-brand text-brand-ink shadow-st-2"
          >
            <ShieldCheck class="h-7 w-7" />
          </div>
          <p class="st-eyebrow mt-5">Monitoring Gateway</p>
          <h1
            class="mt-2 font-display text-[1.9rem] leading-tight font-semibold tracking-[-0.04em] text-ink"
          >
            Subconverter Guard
          </h1>
          <p class="mt-2 text-[0.82rem] text-ink-3">订阅转换监控网关与黑名单管理后台</p>
        </div>

        <div class="st-card p-7 shadow-st-3 sm:p-8">
          <form class="space-y-4" @submit.prevent="submit">
            <div>
              <label for="admin-token" class="st-label">管理密码</label>
              <div class="relative">
                <Lock
                  class="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-ink-3"
                />
                <input
                  id="admin-token"
                  v-model="token"
                  :type="showToken ? 'text' : 'password'"
                  autocomplete="current-password"
                  placeholder="请输入管理密码"
                  class="field h-11 pr-11 pl-10"
                  autofocus
                />
                <button
                  type="button"
                  class="st-icon-btn absolute top-1/2 right-1 h-8 w-8 -translate-y-1/2"
                  :aria-label="showToken ? '隐藏密码' : '显示密码'"
                  :title="showToken ? '隐藏密码' : '显示密码'"
                  @click="showToken = !showToken"
                >
                  <EyeOff v-if="showToken" class="h-4 w-4" />
                  <Eye v-else class="h-4 w-4" />
                </button>
              </div>
            </div>

            <p
              v-if="error"
              class="rounded-field bg-danger-soft px-3 py-2 text-xs font-medium text-danger"
            >
              {{ error }}
            </p>

            <button
              type="submit"
              class="st-btn st-btn--primary h-11 w-full text-[0.9rem]"
              :disabled="loading"
            >
              {{ loading ? "验证中..." : "进入后台" }}
            </button>
          </form>

          <div class="mt-6 flex items-center gap-2 border-t border-line pt-4 text-[11px] text-ink-3">
            <span class="st-dot bg-ok" />
            仅授权管理员可访问 · 会话通过 HttpOnly Cookie 保持
          </div>
        </div>

        <p
          class="mt-6 text-center font-mono text-[10px] tracking-[0.16em] text-ink-3 uppercase"
        >
          Single binary · Rust · SQLite
        </p>
      </div>
    </div>
  </div>
</template>
