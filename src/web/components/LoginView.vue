<script setup lang="ts">
import type { AuthState } from "@shared/types";
import { AlertCircle, Eye, EyeOff, Lock, Moon, Sun } from "lucide-vue-next";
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
    <header class="st-login-bar">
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
      <div class="st-login-brand">
        <BrandMark size="xl" />
        <div class="st-login-brand-copy">
          <span class="st-login-brand-name">Subconverter</span>
          <span class="st-login-brand-sub">订阅转换防护后台</span>
        </div>
      </div>

      <section class="st-login-card" aria-labelledby="login-title">
        <h1 id="login-title" class="st-login-title">登录</h1>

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
  padding: 20px clamp(18px, 4vw, 44px) 36px;
}

.st-login-bar {
  position: relative;
  z-index: 2;
  display: flex;
  justify-content: flex-end;
  width: 100%;
  max-width: 1060px;
  margin: 0 auto;
}

.st-login-theme {
  border-color: var(--st-line);
  background: var(--st-bg);
}

.st-login-main {
  position: relative;
  z-index: 2;
  display: grid;
  grid-template-columns: minmax(0, 1fr) 400px;
  align-items: center;
  gap: clamp(40px, 6vw, 88px);
  flex: 1 1 auto;
  width: 100%;
  max-width: 1060px;
  margin: 0 auto;
  padding: 20px 0 36px;
}

.st-login-brand {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 22px;
  min-width: 0;
}

.st-login-brand-copy {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.st-login-brand-name {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: clamp(2.4rem, 4.3vw, 3.5rem);
  font-weight: 650;
  letter-spacing: -0.045em;
  line-height: 0.95;
  white-space: nowrap;
}

.st-login-brand-sub {
  color: var(--st-ink-3);
  font-size: 0.82rem;
  font-weight: 500;
  letter-spacing: 0.16em;
  line-height: 1.4;
  white-space: nowrap;
}

.st-login-card {
  width: 100%;
  padding: 32px 30px 28px;
  border: 1px solid var(--st-line);
  border-radius: 20px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.st-login-title {
  margin: 0 0 24px;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1.35rem;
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

@media (max-width: 860px) {
  .st-login-main {
    grid-template-columns: minmax(0, 1fr);
    align-content: center;
    gap: 30px;
    max-width: 400px;
    padding: 28px 0 24px;
  }

  .st-login-brand {
    flex-direction: row;
    align-items: center;
    gap: 14px;
  }

  .st-login-brand-copy {
    gap: 2px;
  }

  .st-login-brand-name {
    font-size: 1.35rem;
    letter-spacing: -0.03em;
  }

  .st-login-brand-sub {
    font-size: 0.68rem;
    letter-spacing: 0.08em;
  }

  .st-login-brand :deep(.st-brand-mark--xl) {
    width: 46px;
    height: 46px;
    border-radius: 14px;
  }

  .st-login-brand :deep(.st-brand-mark--xl svg) {
    width: 27px;
    height: 27px;
  }

  .st-login-card {
    padding: 26px 20px 22px;
    border-radius: 18px;
  }
}
</style>
