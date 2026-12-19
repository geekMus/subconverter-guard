<script setup lang="ts">
import type { AuthState } from "@shared/types";
import { AlertCircle, Eye, EyeOff } from "lucide-vue-next";
import { ref } from "vue";
import { api, ApiError } from "../api";
import BrandMark from "./ui/BrandMark.vue";
import ThemeToggle from "./ui/ThemeToggle.vue";
import UiButton from "./ui/UiButton.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";

const emit = defineEmits<{
  authenticated: [state: AuthState];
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
    <header class="st-login-top">
      <div class="st-login-brand">
        <BrandMark size="sm" />
        <span class="st-login-brand-name">Subgate</span>
      </div>
      <ThemeToggle variant="icon" />
    </header>

    <main class="st-login-main">
      <section class="st-login-card" aria-labelledby="login-title">
        <h1 id="login-title" class="st-login-title">登录</h1>

        <form class="st-login-form" @submit.prevent="submit">
          <div>
            <label for="admin-token" class="st-label">管理密码</label>
            <div class="st-login-input-wrap">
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

          <UiButton type="submit" variant="primary" size="lg" block :loading="loading" class="st-login-submit">
            {{ loading ? "登录中..." : "登录" }}
          </UiButton>
        </form>
      </section>
    </main>
  </div>
</template>

<style scoped>
.st-login {
  display: flex;
  flex-direction: column;
  min-height: 100svh;
  padding: 0 16px 48px;
  background: var(--st-canvas);
}

.st-login-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  max-width: 1040px;
  height: 56px;
  margin: 0 auto;
}

.st-login-brand {
  display: inline-flex;
  align-items: center;
  gap: 9px;
}

.st-login-brand-name {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 0.95rem;
  font-weight: 650;
  letter-spacing: -0.02em;
}

.st-login-main {
  display: grid;
  flex: 1;
  place-items: center;
  padding: 24px 0;
}

.st-login-card {
  display: flex;
  flex-direction: column;
  gap: 16px;
  width: min(360px, 100%);
  padding: 24px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.st-login-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1.12rem;
  font-weight: 650;
  letter-spacing: -0.02em;
  line-height: 1.2;
}

.st-login-form {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.st-login-input-wrap {
  position: relative;
}

.st-login-input {
  height: 38px;
  padding-right: 40px;
  font-size: 0.84rem;
}

.st-login-eye {
  position: absolute;
  top: 50%;
  right: 3px;
  width: 32px;
  height: 32px;
  transform: translateY(-50%);
}

.st-login-error {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin: 0;
  padding: 8px 10px;
  border-radius: var(--st-r-sm);
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 0.75rem;
  line-height: 1.45;
}

.st-login-submit {
  height: 38px;
}
</style>
