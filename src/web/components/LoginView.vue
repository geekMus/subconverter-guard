<script setup lang="ts">
import type { AuthState } from "@shared/types";
import { AlertCircle, Eye, EyeOff, Lock } from "lucide-vue-next";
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
    <div class="st-login-backdrop" aria-hidden="true">
      <span class="st-login-grid"></span>
      <span class="st-login-glow"></span>
    </div>

    <header class="st-login-top">
      <div class="st-login-brand">
        <BrandMark size="sm" />
        <div class="st-login-brand-copy">
          <span class="st-login-brand-name">Subconverter</span>
          <span class="st-login-brand-sub">订阅转换防护后台</span>
        </div>
      </div>
      <ThemeToggle variant="icon" class="st-login-theme" />
    </header>

    <main class="st-login-main">
      <section class="st-login-card" aria-labelledby="login-title">
        <div class="st-login-head">
          <span class="st-login-badge" aria-hidden="true"><Lock class="h-4 w-4" /></span>
          <h1 id="login-title" class="st-login-title">登录管理后台</h1>
          <p class="st-login-desc">输入管理密码以继续访问控制台</p>
        </div>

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

        <p class="st-login-foot">仅限授权管理员访问 · 登录会话通过 HttpOnly Cookie 保护</p>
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
  padding: 0 clamp(16px, 4vw, 40px) 32px;
  overflow: hidden;
  background: var(--st-canvas);
}

.st-login-backdrop {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}

.st-login-grid {
  position: absolute;
  inset: 0;
  background-image:
    linear-gradient(to right, var(--st-line) 1px, transparent 1px),
    linear-gradient(to bottom, var(--st-line) 1px, transparent 1px);
  background-size: 64px 64px;
  opacity: 0.55;
  mask-image: radial-gradient(ellipse 75% 62% at 50% 36%, #000 18%, transparent 74%);
  -webkit-mask-image: radial-gradient(ellipse 75% 62% at 50% 36%, #000 18%, transparent 74%);
}

.st-login-glow {
  position: absolute;
  top: -260px;
  left: 50%;
  width: 780px;
  height: 600px;
  transform: translateX(-50%);
  background: radial-gradient(closest-side, var(--st-brand-soft), transparent 72%);
  filter: blur(24px);
  opacity: 0.95;
}

.st-login-top {
  position: relative;
  z-index: 2;
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  max-width: 1160px;
  height: 72px;
  margin: 0 auto;
}

.st-login-brand {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.st-login-brand-copy {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
  line-height: 1.2;
}

.st-login-brand-name {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 0.92rem;
  font-weight: 650;
  letter-spacing: -0.02em;
  white-space: nowrap;
}

.st-login-brand-sub {
  color: var(--st-ink-3);
  font-size: 0.64rem;
  font-weight: 500;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.st-login-top .st-login-theme {
  width: 36px;
  height: 36px;
  border-color: var(--st-line);
  background: var(--st-bg);
}

.st-login-main {
  position: relative;
  z-index: 2;
  display: flex;
  flex: 1 1 auto;
  align-items: center;
  justify-content: center;
  padding: 24px 0 64px;
}

.st-login-card {
  width: 100%;
  max-width: 404px;
  padding: 32px 30px 26px;
  border: 1px solid var(--st-line);
  border-radius: 18px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-3);
}

.st-login-head {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  margin-bottom: 24px;
  text-align: center;
}

.st-login-badge {
  display: grid;
  place-items: center;
  width: 42px;
  height: 42px;
  margin-bottom: 8px;
  border: 1px solid var(--st-brand-line);
  border-radius: 12px;
  background: var(--st-brand-soft);
  color: var(--st-brand);
}

.st-login-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1.35rem;
  font-weight: 650;
  letter-spacing: -0.03em;
  line-height: 1.25;
}

.st-login-desc {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 0.8rem;
}

.st-login-form {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.st-login-input-wrap {
  position: relative;
  margin-top: 6px;
}

.st-login-input {
  width: 100%;
  height: 44px;
  padding: 0 42px 0 12px;
  border-radius: 10px;
  font-size: 0.88rem;
}

.st-login-eye {
  position: absolute;
  top: 50%;
  right: 5px;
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
  border: 1px solid color-mix(in srgb, var(--st-danger) 25%, transparent);
  border-radius: 9px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 0.78rem;
  line-height: 1.45;
}

.st-login-submit {
  width: 100%;
  height: 44px;
  margin-top: 2px;
  border-radius: 10px;
  font-size: 0.88rem;
}

.st-login-foot {
  margin: 18px 0 0;
  color: var(--st-ink-3);
  font-size: 0.68rem;
  line-height: 1.5;
  text-align: center;
}

@media (max-width: 480px) {
  .st-login-top {
    height: 60px;
  }

  .st-login-card {
    padding: 26px 20px 22px;
    border-radius: 16px;
  }
}
</style>
