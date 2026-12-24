<script setup lang="ts">
import { t } from "@shared/i18n";
import { LockKeyhole } from "lucide-vue-next";
import type { AuthState } from "@shared/types";
import { reactive, ref, watch } from "vue";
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
    return;
  }
  if (totpRequired.value && !totp.value.trim()) {
    clearFieldError("token");
    fieldErrors.totp = t("请输入两步验证码");
    error.value = "";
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
      } else if (err.status === 401) {
        fieldErrors.token = err.message;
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
      <div class="st-login-art">
        <span class="st-login-grid"></span>
        <span class="st-login-orb st-login-orb--a"></span>
        <span class="st-login-orb st-login-orb--b"></span>
        <svg class="st-login-routes" viewBox="0 0 720 760" fill="none" preserveAspectRatio="xMaxYMax slice">
          <circle cx="586" cy="596" r="248" stroke="currentColor" stroke-opacity=".08" stroke-width="1.2" />
          <circle cx="586" cy="596" r="170" stroke="currentColor" stroke-opacity=".12" stroke-width="1.2" stroke-dasharray="3 10" stroke-linecap="round" />
          <circle cx="586" cy="596" r="86" stroke="currentColor" stroke-opacity=".16" stroke-width="1.2" />
          <path class="st-login-route-flow" d="M-40 660C120 642 214 560 292 468c64-76 140-120 236-128" stroke="currentColor" stroke-opacity=".24" stroke-width="1.6" stroke-linecap="round" stroke-dasharray="7 11" />
          <path d="M-30 508c148-8 246-70 316-178 46-70 108-108 190-116" stroke="currentColor" stroke-opacity=".12" stroke-width="1.4" stroke-linecap="round" />
          <circle cx="528" cy="340" r="5" fill="currentColor" fill-opacity=".5" />
          <circle cx="356" cy="404" r="4" fill="currentColor" fill-opacity=".35" />
          <circle cx="586" cy="596" r="10" fill="currentColor" fill-opacity=".16" />
          <circle cx="586" cy="596" r="4" fill="currentColor" fill-opacity=".55" />
        </svg>
      </div>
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
        <div class="st-login-controls">
          <LocaleToggle />
          <ThemeToggle with-label />
        </div>
      </header>

      <main class="st-login-main">
        <div class="st-login-card">
          <div class="st-login-head">
            <span class="st-login-badge" aria-hidden="true">
              <LockKeyhole :size="19" :stroke-width="1.9" />
            </span>
            <div class="st-login-headcopy">
              <h1 class="st-login-title">{{ t("登录") }}</h1>
              <p class="st-login-desc">{{ t("输入管理密码以进入控制台") }}</p>
            </div>
          </div>

          <form class="st-login-form" @submit.prevent="submit">
            <div>
              <label for="admin-token" class="st-label st-label--required">{{ t("管理密码") }}</label>
              <el-input
                id="admin-token"
                v-model="token"
                type="password"
                show-password
                autocomplete="current-password"
                :placeholder="t('请输入管理密码')"
                class="st-login-input"
                :class="{ 'st-field-invalid': Boolean(fieldErrors.token) }"
                :aria-invalid="Boolean(fieldErrors.token)"
              />
              <p v-if="fieldErrors.token" class="st-field-error" role="alert">{{ fieldErrors.token }}</p>
            </div>

            <div v-if="totpRequired">
              <label for="admin-totp" class="st-label st-label--required">{{ t("两步验证码") }}</label>
              <el-input
                id="admin-totp"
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
  --st-login-grid-dot: rgba(15, 23, 42, 0.08);
  --st-login-glow-blue: rgba(37, 99, 235, 0.085);
  --st-login-glow-teal: rgba(15, 155, 142, 0.1);
  --st-login-card-glow: rgba(37, 99, 235, 0.16);
  display: grid;
  grid-template-columns: minmax(360px, 0.88fr) minmax(0, 1.12fr);
  min-height: 100svh;
  background: var(--st-canvas);
}

.dark .st-login {
  --st-login-grid-dot: rgba(255, 255, 255, 0.07);
  --st-login-glow-blue: rgba(63, 112, 202, 0.16);
  --st-login-glow-teal: rgba(45, 212, 191, 0.1);
  --st-login-card-glow: rgba(63, 112, 202, 0.16);
}

.st-login-aside {
  position: relative;
  display: flex;
  flex-direction: column;
  justify-content: center;
  overflow: hidden;
  padding: clamp(40px, 6vw, 76px);
  background:
    radial-gradient(120% 80% at 0% 0%, rgba(94, 234, 212, 0.2), transparent 56%),
    radial-gradient(110% 90% at 100% 100%, rgba(23, 55, 150, 0.42), transparent 62%),
    linear-gradient(158deg, #119a8d 0%, #0a7f77 42%, #053d40 100%);
  color: #ffffff;
}

.dark .st-login-aside {
  border-right: 1px solid var(--st-line);
  background:
    radial-gradient(120% 80% at 0% 0%, rgba(45, 212, 191, 0.16), transparent 56%),
    radial-gradient(110% 90% at 100% 100%, rgba(59, 130, 246, 0.12), transparent 60%),
    linear-gradient(158deg, #101a19 0%, #0a1111 48%, #070808 100%);
}

.st-login-art {
  position: absolute;
  inset: 0;
  z-index: 0;
  overflow: hidden;
  pointer-events: none;
}

.st-login-grid {
  position: absolute;
  inset: 0;
  background-image: radial-gradient(circle, rgba(255, 255, 255, 0.28) 1px, transparent 1.3px);
  background-size: 26px 26px;
  -webkit-mask-image: radial-gradient(ellipse 78% 70% at 30% 42%, #000 4%, transparent 72%);
  mask-image: radial-gradient(ellipse 78% 70% at 30% 42%, #000 4%, transparent 72%);
  opacity: 0.5;
}

.st-login-orb {
  position: absolute;
  border-radius: 999px;
  filter: blur(72px);
}

.st-login-orb--a {
  top: -12%;
  right: 4%;
  width: min(430px, 58vw);
  height: min(430px, 58vw);
  background: rgba(94, 234, 212, 0.3);
  animation: stLoginDrift 18s ease-in-out infinite alternate;
}

.st-login-orb--b {
  bottom: -20%;
  left: -8%;
  width: min(480px, 62vw);
  height: min(480px, 62vw);
  background: rgba(37, 99, 235, 0.28);
  animation: stLoginDrift 22s ease-in-out infinite alternate-reverse;
}

.dark .st-login-orb--a {
  background: rgba(45, 212, 191, 0.16);
}

.dark .st-login-orb--b {
  background: rgba(59, 130, 246, 0.14);
}

.st-login-routes {
  position: absolute;
  right: -4%;
  bottom: -6%;
  width: min(90%, 640px);
  height: auto;
  aspect-ratio: 720 / 760;
  color: #ffffff;
}

.dark .st-login-routes {
  color: #9fe8df;
  opacity: 0.62;
}

.st-login-route-flow {
  animation: stLoginFlow 24s linear infinite;
}

@keyframes stLoginFlow {
  to {
    stroke-dashoffset: -180;
  }
}

@keyframes stLoginDrift {
  from {
    transform: translate3d(-12px, -8px, 0) scale(0.95);
  }
  to {
    transform: translate3d(14px, 12px, 0) scale(1.06);
  }
}

.st-login-aside-brand {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 15px;
  max-width: 400px;
  animation: stLoginCardIn 0.6s cubic-bezier(0.22, 1, 0.36, 1) both;
}

.st-login-mark {
  width: 76px;
  height: 76px;
  border-radius: 21px;
  border: 2px solid rgba(255, 255, 255, 0.72);
  box-shadow:
    0 22px 48px -18px rgba(0, 0, 0, 0.55),
    0 0 0 7px rgba(255, 255, 255, 0.08);
}

.st-login-mark.st-brand-mark--default {
  border: 0;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
  filter: drop-shadow(0 18px 30px rgba(0, 0, 0, 0.5));
}

.st-login-wordmark {
  color: #ffffff;
  font-family: var(--st-font-display);
  font-size: clamp(2.3rem, 3.4vw, 3rem);
  font-weight: 650;
  letter-spacing: -0.045em;
  line-height: 1;
  text-shadow: 0 10px 30px rgba(0, 0, 0, 0.18);
}

.st-login-sub {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  color: rgba(255, 255, 255, 0.78);
  font-size: 0.8rem;
  font-weight: 500;
  letter-spacing: 0.14em;
  line-height: 1.5;
}

.st-login-sub::before {
  content: "";
  flex: none;
  width: 24px;
  height: 1px;
  background: rgba(255, 255, 255, 0.45);
}

.st-login-panel {
  position: relative;
  isolation: isolate;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 100svh;
  overflow: hidden;
  padding: 0 clamp(20px, 4vw, 44px) 40px;
  background: var(--st-canvas);
}

.st-login-panel::before {
  content: "";
  position: absolute;
  inset: 0;
  z-index: -2;
  background:
    radial-gradient(ellipse 58% 46% at 86% 4%, var(--st-login-glow-blue), transparent 70%),
    radial-gradient(ellipse 52% 42% at 8% 96%, var(--st-login-glow-teal), transparent 72%);
  pointer-events: none;
}

.st-login-panel::after {
  content: "";
  position: absolute;
  inset: 0;
  z-index: -1;
  background-image: radial-gradient(circle, var(--st-login-grid-dot) 1px, transparent 1.3px);
  background-size: 24px 24px;
  -webkit-mask-image: radial-gradient(ellipse 64% 60% at 50% 46%, #000 6%, transparent 72%);
  mask-image: radial-gradient(ellipse 64% 60% at 50% 46%, #000 6%, transparent 72%);
  pointer-events: none;
}

.st-login-top {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  height: 68px;
  flex: 0 0 auto;
}

.st-login-controls {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 2px;
  height: 44px;
  padding: 3px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-bg) 78%, transparent);
  box-shadow: var(--st-shadow-1);
  -webkit-backdrop-filter: blur(10px);
  backdrop-filter: blur(10px);
}

/* 语言与主题切换作为胶囊内等高、同圆角的分段控件，悬停与展开态也保持完整胶囊轮廓 */
.st-login-controls :deep(.st-locale-btn.el-button),
.st-login-controls :deep(.st-theme-icon-btn) {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: auto;
  min-width: 0;
  height: 36px;
  min-height: 36px;
  margin: 0;
  padding: 0 12px;
  border: 1px solid transparent;
  border-radius: 999px;
  background: transparent;
  box-shadow: none;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  transition:
    color 0.18s var(--st-ease),
    background-color 0.18s var(--st-ease),
    border-color 0.18s var(--st-ease),
    box-shadow 0.18s var(--st-ease),
    transform 0.18s var(--st-ease);
}

.st-login-controls :deep(.st-locale-btn__inner),
.st-login-controls :deep(.st-theme-icon-btn__inner) {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-width: 0;
  line-height: 1;
}

.st-login-controls :deep(.st-locale-btn__ico),
.st-login-controls :deep(.st-theme-icon-btn__ico) {
  flex: none;
  width: 16px;
  height: 16px;
}

.st-login-controls :deep(.st-locale-btn__chevron) {
  flex: none;
  width: 13px;
  height: 13px;
  margin-left: 3px;
  opacity: 0.72;
}

.st-login-controls :deep(.st-theme-icon-btn__label) {
  display: inline-block;
  white-space: nowrap;
}

@media (hover: hover) and (pointer: fine) {
  .st-login-controls :deep(.st-locale-btn.el-button:hover),
  .st-login-controls :deep(.st-theme-icon-btn:hover) {
    border-color: transparent;
    background: color-mix(in srgb, var(--st-ink) 6%, transparent);
    color: var(--st-ink);
  }
}

.st-login-controls :deep(.st-locale-btn.el-button[aria-expanded="true"]) {
  border-color: var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink);
  box-shadow: 0 1px 2px rgba(15, 23, 42, 0.08);
}

.dark .st-login-controls :deep(.st-locale-btn.el-button[aria-expanded="true"]) {
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.45);
}

.st-login-controls :deep(.st-theme-icon-btn:active) {
  transform: scale(0.96);
}

.st-login-controls :deep(.st-locale-btn.el-button:focus-visible),
.st-login-controls :deep(.st-theme-icon-btn:focus-visible) {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}

.st-login-mobile-brand {
  display: none;
  align-items: center;
  gap: 9px;
  min-width: 0;
}

.st-login-mobile-name {
  overflow: hidden;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1rem;
  font-weight: 650;
  letter-spacing: -0.02em;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-login-main {
  position: relative;
  z-index: 1;
  display: grid;
  flex: 1;
  place-items: center;
  padding: 20px 0 48px;
}

.st-login-card {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 22px;
  width: min(404px, 100%);
  padding: 30px 30px 28px;
  border: 1px solid var(--st-line);
  border-radius: 20px;
  background: var(--st-bg);
  box-shadow:
    0 1px 2px rgba(15, 23, 42, 0.05),
    0 18px 44px -22px rgba(15, 23, 42, 0.28),
    0 42px 84px -48px var(--st-login-card-glow);
  animation: stLoginCardIn 0.55s cubic-bezier(0.22, 1, 0.36, 1) both;
}

.dark .st-login-card {
  box-shadow:
    0 1px 2px rgba(0, 0, 0, 0.5),
    0 22px 48px -24px rgba(0, 0, 0, 0.85),
    0 48px 90px -52px var(--st-login-card-glow);
}

.st-login-head {
  display: flex;
  align-items: center;
  gap: 13px;
}

.st-login-badge {
  display: inline-grid;
  flex: none;
  place-items: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--st-brand-line);
  border-radius: 13px;
  background: linear-gradient(145deg, var(--st-brand-soft), color-mix(in srgb, var(--st-teal-soft) 70%, transparent));
  color: var(--st-brand-text);
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.4);
}

.dark .st-login-badge {
  color: #9db9eb;
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.06);
}

.st-login-headcopy {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.st-login-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 1.5rem;
  font-weight: 650;
  letter-spacing: -0.03em;
  line-height: 1.15;
}

.st-login-desc {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 0.8rem;
  line-height: 1.5;
}

.st-login-form {
  display: flex;
  flex-direction: column;
  gap: 15px;
}

.st-login-form .st-label {
  margin-bottom: 6px;
  color: var(--st-ink-2);
  font-size: 0.8rem;
  font-weight: 600;
}

.st-login-input :deep(.el-input__wrapper) {
  height: 42px;
  padding: 0 12px;
  border-radius: 11px;
}

.st-login-input :deep(.el-input__inner) {
  height: 40px;
  font-size: 0.88rem;
}

.st-login-form :deep(.st-el-checkbox) {
  height: 22px;
  font-size: 0.8rem;
}

.st-login-error.el-alert {
  padding: 9px 11px;
  border-radius: 10px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 0.78rem;
  line-height: 1.45;
}

.st-login-error.el-alert :deep(.el-alert__title),
.st-login-error.el-alert :deep(.el-alert__icon) {
  color: var(--st-danger);
  font-size: inherit;
}

.st-login .st-login-card .st-login-submit {
  height: 44px;
  border-radius: 11px;
  font-size: 0.9rem;
  font-weight: 650;
  letter-spacing: 0.01em;
  box-shadow: 0 12px 24px -14px color-mix(in srgb, var(--st-brand) 78%, transparent);
  transition:
    transform var(--st-t) var(--st-ease),
    box-shadow var(--st-t) var(--st-ease),
    background-color var(--st-t) var(--st-ease);
}

@media (hover: hover) and (pointer: fine) {
  .st-login .st-login-card .st-login-submit:hover:not(.is-loading):not(.is-disabled) {
    transform: translateY(-1px);
    box-shadow: 0 16px 28px -14px color-mix(in srgb, var(--st-brand) 84%, transparent);
  }
}

.st-login .st-login-card .st-login-submit:active:not(.is-loading):not(.is-disabled) {
  transform: translateY(0);
}

@keyframes stLoginCardIn {
  from {
    opacity: 0;
    transform: translateY(10px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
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
    height: 58px;
  }

  .st-login-mobile-brand {
    display: inline-flex;
  }

  .st-login-card {
    gap: 20px;
    padding: 26px 22px 24px;
    border-radius: 18px;
  }
}

@media (max-width: 639px) {
  .st-login-main {
    padding: 14px 0 36px;
  }

  .st-login-badge {
    width: 42px;
    height: 42px;
    border-radius: 12px;
  }

  .st-login-title {
    font-size: 1.42rem;
  }

  .st-login-desc {
    font-size: 0.82rem;
  }

  .st-login-card {
    gap: 20px;
    padding: 24px 20px 22px;
    border-radius: 18px;
  }

  .st-login-form {
    gap: 16px;
  }

  .st-login-controls :deep(.st-locale-btn.el-button),
  .st-login-controls :deep(.st-theme-icon-btn) {
    gap: 4px;
    padding: 0 9px;
    font-size: 12px;
  }

  .st-login-controls :deep(.st-locale-btn__inner),
  .st-login-controls :deep(.st-theme-icon-btn__inner) {
    gap: 4px;
  }

  .st-login-controls :deep(.st-locale-btn__chevron) {
    margin-left: 2px;
  }

  .st-login-input :deep(.el-input__wrapper) {
    height: 48px;
    padding: 0 13px;
    border-radius: 12px;
  }

  .st-login-input :deep(.el-input__inner) {
    height: 46px;
    font-size: 16px;
  }

  .st-login .st-login-card .st-login-submit {
    height: 48px;
    border-radius: 12px;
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

@media (max-width: 359px) {
  .st-login-controls :deep(.st-theme-icon-btn) {
    width: 36px;
    padding: 0;
  }

  .st-login-controls :deep(.st-theme-icon-btn__label) {
    display: none;
  }
}
</style>