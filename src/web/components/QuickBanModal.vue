<script setup lang="ts">
import type { BlacklistInput, BlacklistType } from "@shared/types";
import { ShieldBan, X } from "lucide-vue-next";
import { ref, watch } from "vue";
import { BLACKLIST_TYPE_META } from "../format";

const props = defineProps<{
  open: boolean;
  initialType?: BlacklistType;
  initialPattern?: string;
  initialReason?: string;
}>();

const emit = defineEmits<{
  close: [];
  submit: [payload: BlacklistInput];
}>();

const type = ref<BlacklistType>("ip");
const pattern = ref("");
const reason = ref("");
const duration = ref<string>("permanent");
const submitting = ref(false);
const error = ref("");

const DURATION_OPTIONS = [
  { label: "1 小时", value: "60" },
  { label: "24 小时", value: "1440" },
  { label: "7 天", value: "10080" },
  { label: "30 天", value: "43200" },
  { label: "永久封禁", value: "permanent" },
];

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      type.value = props.initialType ?? "ip";
      pattern.value = props.initialPattern ?? "";
      reason.value = props.initialReason ?? "";
      duration.value = "permanent";
      error.value = "";
      submitting.value = false;
    }
  },
);

function handleSubmit() {
  if (!pattern.value.trim()) {
    error.value = "请输入要拦截的内容";
    return;
  }
  error.value = "";
  const expiresInMinutes = duration.value === "permanent" ? null : Number(duration.value);
  emit("submit", {
    type: type.value,
    pattern: pattern.value.trim(),
    reason: reason.value.trim(),
    enabled: true,
    expiresInMinutes,
  });
}
</script>

<template>
  <Teleport to="body">
    <div
      v-if="open"
      class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 p-4 backdrop-blur-xs"
      @click.self="emit('close')"
    >
      <div class="panel w-full max-w-md rounded-2xl p-6 shadow-2xl">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2.5">
            <div class="flex h-9 w-9 items-center justify-center rounded-xl bg-rose-500/12 text-rose-500">
              <ShieldBan class="h-4.5 w-4.5" />
            </div>
            <div>
              <h3 class="text-main text-base font-semibold">添加黑名单规则</h3>
              <p class="text-dim text-xs">保存后立即生效，无需重启服务</p>
            </div>
          </div>
          <button
            type="button"
            class="text-dim hover:text-main rounded-lg p-1.5 transition"
            @click="emit('close')"
          >
            <X class="h-4 w-4" />
          </button>
        </div>

        <form class="mt-5 space-y-4" @submit.prevent="handleSubmit">
          <div>
            <label class="text-sub mb-1.5 block text-xs font-medium">规则类型</label>
            <select
              v-model="type"
              class="panel text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:border-sky-500"
            >
              <option v-for="(meta, key) in BLACKLIST_TYPE_META" :key="key" :value="key">
                {{ meta.label }} — {{ meta.hint }}
              </option>
            </select>
          </div>

          <div>
            <label class="text-sub mb-1.5 block text-xs font-medium">匹配内容</label>
            <input
              v-model="pattern"
              type="text"
              :placeholder="BLACKLIST_TYPE_META[type].placeholder"
              class="panel mono text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:border-sky-500"
              autofocus
            />
          </div>

          <div>
            <label class="text-sub mb-1.5 block text-xs font-medium">封禁时长</label>
            <div class="grid grid-cols-5 gap-1.5">
              <button
                v-for="opt in DURATION_OPTIONS"
                :key="opt.value"
                type="button"
                class="rounded-lg border px-2 py-1.5 text-xs font-medium transition"
                :class="
                  duration === opt.value
                    ? 'border-sky-500 bg-sky-500/12 text-sky-600 dark:text-sky-400'
                    : 'border-line text-sub hover:border-slate-400 dark:hover:border-slate-600'
                "
                @click="duration = opt.value"
              >
                {{ opt.label }}
              </button>
            </div>
          </div>

          <div>
            <label class="text-sub mb-1.5 block text-xs font-medium">封禁备注（可选）</label>
            <input
              v-model="reason"
              type="text"
              placeholder="例如 高频异常调用 / 未知订阅来源"
              class="panel text-main w-full rounded-lg px-3 py-2 text-sm outline-none focus:border-sky-500"
            />
          </div>

          <p v-if="error" class="text-xs text-rose-500">{{ error }}</p>

          <div class="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              class="border-line text-sub hover:text-main rounded-lg border px-4 py-2 text-sm font-medium transition"
              @click="emit('close')"
            >
              取消
            </button>
            <button
              type="submit"
              :disabled="submitting"
              class="rounded-lg bg-rose-600 px-4 py-2 text-sm font-medium text-white transition hover:bg-rose-500 disabled:opacity-50"
            >
              确认拉黑
            </button>
          </div>
        </form>
      </div>
    </div>
  </Teleport>
</template>
