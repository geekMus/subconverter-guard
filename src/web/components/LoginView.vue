<script setup lang="ts">
import type { AuthState } from "@shared/types";
import { Eye, EyeOff, Lock, Moon, ShieldCheck, Sun } from "lucide-vue-next";
import { ref } from "vue";
import { api, ApiError } from "../api";

defineProps<{
  isDark: boolean;
}>();

const emit = defineEmits<{
  authenticated: [state: AuthState];
  toggleTheme: [];
}>();

const token = ref("");
const showToken = ref(false);
const remember = ref(true);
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
    const state = await api.login(token.value.trim(), remember.value);
    emit("authenticated", state);
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : "登录失败，请重试";
  } finally {
    loading.value = false;
  }
}
</script>

<template>
  <div class="st-root flex min-h-screen flex-col px-4 py-5 sm:px-6">
    <header class="relative z-10 mx-auto flex w-full max-w-6xl items-center justify-between gap-3">
      <div class="flex items-center gap-2.5">
        <div
          class="flex h-8 w-8 items-center justify-center rounded-[11px] bg-brand text-brand-ink shadow-st-1"
        >
          <ShieldCheck class="h-[18px] w-[18px]" />
        </div>
        <span class="font-display text-[0.95rem] font-semibold tracking-[-0.02em] text-ink">
          Subconverter Guard
        </span>
      </div>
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
    </header>

    <main class="relative z-10 flex flex-1 items-center justify-center py-10">
      <div class="w-full max-w-sm">
        <div class="st-card p-6 shadow-st-3 sm:p-7">
          <h1 class="mb-5 font-display text-[1.15rem] font-semibold tracking-[-0.02em] text-ink">
            登录
          </h1>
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

            <label
              class="flex cursor-pointer items-start gap-2.5 rounded-field border border-line bg-soft px-3 py-2.5"
            >
              <input
                v-model="remember"
                type="checkbox"
                class="mt-0.5 h-4 w-4 shrink-0 accent-[var(--st-brand)]"
              />
              <span class="min-w-0">
                <span class="block text-xs font-medium text-ink">记住密码（30 天免登录）</span>
                <span class="mt-0.5 block text-[11px] leading-relaxed text-ink-3">
                  仅保存加密登录凭证，不保存明文密码；30 天内再次访问会自动登录并续期 30 天。
                </span>
              </span>
            </label>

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
              {{ loading ? "登录中..." : "登录" }}
            </button>
          </form>
        </div>

      </div>
    </main>
  </div>
</template>
