<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AuthState } from "@shared/types";
import { nextTick, reactive, ref, watch } from "vue";
import { api, ApiError } from "../api";
import { branding } from "../branding";
import BrandMark from "./ui/BrandMark.vue";
import LocaleToggle from "./ui/LocaleToggle.vue";
import ThemeToggle from "./ui/ThemeToggle.vue";
import UiButton from "./ui/UiButton.vue";
import UiCheckbox from "./ui/UiCheckbox.vue";

const emit = defineEmits<{
  authenticated: [state: AuthState];
}>();

const token = ref("");
const remember = ref(true);
const loading = ref(false);
const error = ref("");
const totp = ref("");
const totpRequired = ref(false);
const totpInput = ref<{ focus: () => void } | null>(null);
const tokenInput = ref<{ focus: () => void } | null>(null);
const fieldErrors = reactive<Record<string, string>>({});

function clearFieldError(key: string) {
  delete fieldErrors[key];
}

watch(token, () => {
  clearFieldError("token");
  error.value = "";
});
watch(totp, () => {
  clearFieldError("totp");
  error.value = "";
});
watch(totpRequired, (required) => {
  if (!required) clearFieldError("totp");
});

async function submit() {
  if (!token.value.trim()) {
    clearFieldError("totp");
    fieldErrors.token = t("请输入管理密码");
    error.value = "";
    await nextTick();
    tokenInput.value?.focus();
    return;
  }
  if (totpRequired.value && !totp.value.trim()) {
    clearFieldError("token");
    fieldErrors.totp = t("请输入两步验证码");
    error.value = "";
    await nextTick();
    totpInput.value?.focus();
    return;
  }
  loading.value = true;
  error.value = "";
  clearFieldError("token");
  clearFieldError("totp");
  try {
    const state = await api.login(token.value, remember.value, totp.value.trim() || undefined);
    emit("authenticated", state);
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.totpRequired) {
        totpRequired.value = true;
        fieldErrors.totp = err.message;
        await nextTick();
        totpInput.value?.focus();
      } else if (err.status === 401) {
        fieldErrors.token = err.message;
        await nextTick();
        tokenInput.value?.focus();
      } else {
        error.value = err.message;
      }
    } else {
      error.value = t("登录失败，请检查密码后重试");
    }
  } finally {
    loading.value = false;
  }
}
</script>

<template>
  <div class="st-root st-login">
    <aside class="st-login-aside" aria-hidden="true">
      <div class="st-login-aside-brand">
        <BrandMark size="xl" class="st-login-mark" />
        <div class="st-login-wordmark">{{ branding.name }}</div>
        <div class="st-login-sub">{{ t("订阅转换防护后台") }}</div>
      </div>
    </aside>

    <section class="st-login-panel">
      <header class="st-login-top">
        <div class="st-login-mobile-brand">
          <BrandMark size="sm" />
          <span class="st-login-mobile-name">{{ branding.name }}</span>
        </div>
        <LocaleToggle />
        <ThemeToggle />
      </header>

      <main class="st-login-main">
        <div class="st-login-card">
          <h1 class="st-login-title">{{ t("登录") }}</h1>

          <form class="st-login-form" @submit.prevent="submit">
            <div>
              <label for="admin-token" class="st-label st-label--required">{{ t("管理密码") }}</label>
              <el-input
                id="admin-token"
                ref="tokenInput"
                v-model="token"
                type="password"
                show-password
                autocomplete="current-password"
                :placeholder="t('请输入管理密码')"
                class="st-login-input"
                :class="{ 'st-field-invalid': Boolean(fieldErrors.token) }"
                :aria-invalid="Boolean(fieldErrors.token)"
                autofocus
              />
              <p v-if="fieldErrors.token" class="st-field-error" role="alert">{{ fieldErrors.token }}</p>
            </div>

            <div v-if="totpRequired">
              <label for="admin-totp" class="st-label st-label--required">{{ t("两步验证码") }}</label>
              <el-input
                id="admin-totp"
                ref="totpInput"
                v-model="totp"
                type="text"
                inputmode="numeric"
                maxlength="6"
                autocomplete="one-time-code"
                :placeholder="t('6 位验证码')"
                class="mono st-login-input"
                :class="{ 'st-field-invalid': Boolean(fieldErrors.totp) }"
                :aria-invalid="Boolean(fieldErrors.totp)"
              />
              <p v-if="fieldErrors.totp" class="st-field-error" role="alert">{{ fieldErrors.totp }}</p>
            </div>

            <UiCheckbox v-model="remember" :label="t('保持登录')" />

            <el-alert
              v-if="error"
              :title="error"
              type="error"
              :closable="false"
              show-icon
              class="st-login-error"
            />

            <UiButton type="submit" variant="primary" size="lg" block :loading="loading" class="st-login-submit">
              {{ loading ? t("登录中…") : t("登录") }}
            </UiButton>
          </form>
        </div>
      </main>
    </section>
  </div>
</template>

<style scoped>
.st-login {
  display: grid;
  grid-template-columns: minmax(340px, 0.85fr) minmax(0, 1.15fr);
  min-height: 100svh;
  background: var(--st-canvas);
}

.st-login-aside {
  position: relative;
  display: flex;
  flex-direction: column;
  justify-content: center;
  overflow: hidden;
  padding: clamp(32px, 5vw, 64px);
  background: linear-gradient(155deg, #0f9b8e 0%, #0b837a 44%, #064b4a 100%);
  color: #ffffff;
}

.dark .st-login-aside {
  border-right: 1px solid var(--st-line);
  background:
    radial-gradient(circle at 30% 34%, rgba(79, 179, 166, 0.12), transparent 55%),
    linear-gradient(155deg, #1a1a1a 0%, #111111 55%, #0a0a0a 100%);
}

.st-login-aside-brand {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 14px;
  max-width: 360px;
}

.st-login-mark {
  width: 72px;
  height: 72px;
  border-radius: 20px;
  border: 2px solid rgba(255, 255, 255, 0.72);
  box-shadow: 0 20px 44px -18px rgba(0, 0, 0, 0.5);
}
.st-login-mark.st-brand-mark--default {
  border: 0;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
  filter: drop-shadow(0 18px 28px rgba(0, 0, 0, 0.48));
}

.st-login-wordmark {
  color: #ffffff;
  font-family: var(--st-font-display);
  font-size: clamp(2.1rem, 3.2vw, 2.8rem);
  font-weight: 650;
  letter-spacing: -0.045em;
  line-height: 1;
}

.st-login-sub {
  color: rgba(255, 255, 255, 0.74);
  font-size: 0.78rem;
  font-weight: 500;
  letter-spacing: 0.14em;
}

.st-login-panel {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 100svh;
  padding: 0 clamp(18px, 4vw, 40px) 40px;
  background: var(--st-canvas);
}

.st-login-top {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  height: 60px;
}

.st-login-mobile-brand {
  display: none;
  align-items: center;
  gap: 9px;
}

.st-login-mobile-name {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 0.98rem;
  font-weight: 650;
  letter-spacing: -0.02em;
}

.st-login-main {
  display: grid;
  flex: 1;
  place-items: center;
  padding: 16px 0;
}

.st-login-card {
  display: flex;
  flex-direction: column;
  gap: 16px;
  width: min(360px, 100%);
  padding: 26px;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.st-login-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1.22rem;
  font-weight: 650;
  letter-spacing: -0.025em;
  line-height: 1.2;
}

.st-login-form {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.st-login-input :deep(.el-input__wrapper) {
  height: 38px;
  padding: 0 11px;
}

.st-login-input :deep(.el-input__inner) {
  height: 36px;
  font-size: 0.84rem;
}

.st-login-error.el-alert {
  padding: 8px 10px;
  border-radius: var(--st-r-sm);
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 0.75rem;
  line-height: 1.45;
}

.st-login-error.el-alert :deep(.el-alert__title),
.st-login-error.el-alert :deep(.el-alert__icon) {
  color: var(--st-danger);
  font-size: inherit;
}

.st-login-submit {
  height: 38px;
}

@media (max-width: 900px) {
  .st-login {
    grid-template-columns: minmax(0, 1fr);
  }

  .st-login-aside {
    display: none;
  }

  .st-login-panel {
    padding: 0 16px 32px;
  }

  .st-login-top {
    justify-content: space-between;
    height: 54px;
  }

  .st-login-mobile-brand {
    display: inline-flex;
  }

  .st-login-card {
    padding: 22px 20px;
    border-radius: 12px;
  }
}

@media (max-width: 639px) {
  .st-login-title {
    font-size: 1.35rem;
  }

  .st-login-card {
    gap: 16px;
    padding: 24px 20px;
    border-radius: 14px;
  }

  .st-login-input :deep(.el-input__wrapper) {
    height: 46px;
    padding: 0 13px;
  }

  .st-login-input :deep(.el-input__inner) {
    height: 44px;
    font-size: 16px;
  }

  .st-login-submit {
    height: 46px;
    font-size: 15px;
  }

  .st-login-error.el-alert {
    padding: 10px 12px;
    font-size: 13px;
  }

  .st-login-error.el-alert :deep(.el-alert__title),
  .st-login-error.el-alert :deep(.el-alert__icon) {
    font-size: 13px;
  }
}
</style>
