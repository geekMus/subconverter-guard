<script setup lang="ts">
import type { AuthState } from "@shared/types";
import { AlertCircle, Eye, EyeOff, Lock, LogIn, Moon, Sun } from "lucide-vue-next";
import { ref } from "vue";
import { api, ApiError } from "../api";
import BrandMark from "./ui/BrandMark.vue";
import UiButton from "./ui/UiButton.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";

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
  <div class="st-root st-login">
    <div class="st-login-glow" aria-hidden="true"></div>

    <header class="st-login-header">
      <div class="st-login-brand">
        <BrandMark size="sm" />
        <span class="st-login-brand-text">
          <span class="st-login-brand-name">Subconverter</span>
          <span class="st-login-brand-sub">订阅转换防护后台</span>
        </span>
      </div>
      <button
        type="button"
        class="st-icon-btn st-login-theme"
        :title="isDark ? '切换浅色' : '切换深色'"
        :aria-label="isDark ? '切换浅色' : '切换深色'"
        @click="emit('toggleTheme')"
      >
        <Sun v-if="isDark" class="h-4 w-4" />
        <Moon v-else class="h-4 w-4" />
      </button>
    </header>

    <main class="st-login-main">
      <section class="st-login-card">
        <div class="st-login-card-head">
          <BrandMark size="xl" />
          <h1 class="st-login-title">登录</h1>
        </div>

        <form class="st-login-form" @submit.prevent="submit">
          <div>
            <label for="admin-token" class="st-label">管理密码</label>
            <div class="st-login-input-wrap">
              <Lock class="st-login-input-icon" aria-hidden="true" />
              <input
                id="admin-token"
                v-model="token"
                :type="showToken ? 'text' : 'password'"
                autocomplete="current-password"
                placeholder="请输入管理密码"
                class="field st-login-input"
                autofocus
              />
              <button
                type="button"
                class="st-icon-btn st-login-eye"
                :aria-label="showToken ? '隐藏密码' : '显示密码'"
                :title="showToken ? '隐藏密码' : '显示密码'"
                @click="showToken = !showToken"
              >
                <EyeOff v-if="showToken" class="h-4 w-4" />
                <Eye v-else class="h-4 w-4" />
              </button>
            </div>
          </div>

          <UiCheckbox v-model="remember" label="记住密码（30 天免登录）" />

          <p v-if="error" class="st-login-error" role="alert">
            <AlertCircle class="h-4 w-4 shrink-0" />
            <span>{{ error }}</span>
          </p>

          <UiButton
            type="submit"
            variant="primary"
            size="lg"
            block
            :loading="loading"
            class="st-login-submit"
          >
            <LogIn v-if="!loading" class="h-4 w-4" />
            {{ loading ? "登录中..." : "登录" }}
          </UiButton>
        </form>
      </section>
    </main>
  </div>
</template>

<style scoped>
.st-login {
  position: relative;
  display: flex;
  flex-direction: column;
  min-height: 100svh;
  padding: 20px clamp(16px, 4vw, 40px) 28px;
  overflow: hidden;
}

.st-login-glow {
  position: fixed;
  inset: 0;
  z-index: 0;
  pointer-events: none;
  background:
    radial-gradient(640px 420px at 50% 18%, color-mix(in srgb, var(--st-brand) 16%, transparent), transparent 72%),
    radial-gradient(460px 320px at 82% 88%, color-mix(in srgb, var(--st-brand) 9%, transparent), transparent 75%);
}

.st-login-glow::before {
  content: "";
  position: absolute;
  left: 50%;
  top: 46%;
  width: min(660px, 86vw);
  aspect-ratio: 1;
  border-radius: 50%;
  border: 1px solid color-mix(in srgb, var(--st-brand) 16%, transparent);
  box-shadow:
    0 0 0 68px color-mix(in srgb, var(--st-brand) 5%, transparent),
    0 0 0 160px color-mix(in srgb, var(--st-brand) 3%, transparent);
  transform: translate(-50%, -50%);
}

.st-login-header {
  position: relative;
  z-index: 2;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  max-width: 1120px;
  margin: 0 auto;
}

.st-login-brand {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.st-login-brand-text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
  line-height: 1.2;
}

.st-login-brand-name {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 0.95rem;
  font-weight: 600;
  letter-spacing: -0.02em;
  white-space: nowrap;
}

.st-login-brand-sub {
  color: var(--st-ink-3);
  font-size: 0.66rem;
  font-weight: 500;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.st-login-theme {
  border-color: var(--st-line);
  background: color-mix(in srgb, var(--st-bg) 78%, transparent);
  backdrop-filter: blur(12px);
}

.st-login-main {
  position: relative;
  z-index: 2;
  display: flex;
  flex: 1;
  align-items: center;
  justify-content: center;
  padding: 40px 0;
}

.st-login-card {
  width: 100%;
  max-width: 394px;
  padding: 30px 30px 28px;
  border: 1px solid color-mix(in srgb, var(--st-line) 84%, transparent);
  border-radius: 24px;
  background: color-mix(in srgb, var(--st-bg) 86%, transparent);
  box-shadow: var(--st-shadow-3);
  backdrop-filter: blur(22px) saturate(140%);
}

.st-login-card-head {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  margin-bottom: 24px;
}

.st-login-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1.32rem;
  font-weight: 650;
  letter-spacing: -0.03em;
  line-height: 1.2;
}

.st-login-form {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.st-login-input-wrap {
  position: relative;
}

.st-login-input-icon {
  position: absolute;
  top: 50%;
  left: 14px;
  z-index: 1;
  width: 16px;
  height: 16px;
  color: var(--st-ink-3);
  transform: translateY(-50%);
  pointer-events: none;
}

.st-login-input {
  height: 46px;
  padding: 0 44px 0 40px;
  border-radius: 12px;
  font-size: 0.88rem;
}

.st-login-eye {
  position: absolute;
  top: 50%;
  right: 6px;
  width: 34px;
  height: 34px;
  transform: translateY(-50%);
}

.st-login-error {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--st-r-sm);
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 0.78rem;
  line-height: 1.45;
}

.st-login-submit {
  width: 100%;
  height: 46px;
  margin-top: 2px;
  border-radius: 12px;
  font-size: 0.9rem;
}

@media (max-width: 480px) {
  .st-login-card {
    padding: 26px 20px 22px;
    border-radius: 20px;
  }
}
</style>
