<script setup lang="ts">
import { Lock, ShieldCheck } from "lucide-vue-next";
import { ref } from "vue";
import { api, ApiError } from "../api";

const emit = defineEmits<{
  authenticated: [];
}>();

const token = ref("");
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
  <div class="flex min-h-screen items-center justify-center p-4">
    <div class="panel w-full max-w-sm rounded-2xl p-8 shadow-xl">
      <div class="flex flex-col items-center text-center">
        <div class="flex h-12 w-12 items-center justify-center rounded-2xl bg-sky-500/12 text-sky-500">
          <ShieldCheck class="h-6 w-6" />
        </div>
        <h1 class="text-main mt-4 text-xl font-semibold tracking-tight">Subconverter Guard</h1>
        <p class="text-dim mt-1 text-sm">订阅转换监控网关与黑名单后台</p>
      </div>

      <form class="mt-6 space-y-4" @submit.prevent="submit">
        <div>
          <label class="text-sub mb-1.5 block text-xs font-medium">管理密码（ADMIN_TOKEN）</label>
          <div class="relative">
            <Lock class="text-dim absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2" />
            <input
              v-model="token"
              type="password"
              autocomplete="current-password"
              placeholder="请输入 ADMIN_TOKEN"
              class="panel text-main w-full rounded-lg py-2.5 pr-3 pl-9 text-sm outline-none focus:border-sky-500"
              autofocus
            />
          </div>
        </div>

        <p v-if="error" class="rounded-lg bg-rose-500/10 px-3 py-2 text-xs text-rose-500">{{ error }}</p>

        <button
          type="submit"
          :disabled="loading"
          class="w-full rounded-lg bg-sky-600 py-2.5 text-sm font-medium text-white transition hover:bg-sky-500 disabled:opacity-50"
        >
          {{ loading ? "验证中..." : "进入后台" }}
        </button>
      </form>
    </div>
  </div>
</template>
