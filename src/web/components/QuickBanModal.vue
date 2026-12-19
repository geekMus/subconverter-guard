<script setup lang="ts">
import type { BlacklistInput, BlacklistType } from "@shared/types";
import { ShieldBan } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { BLACKLIST_TYPE_META } from "../format";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    initialType?: BlacklistType;
    initialPattern?: string;
    initialReason?: string;
    submitting?: boolean;
  }>(),
  { submitting: false },
);

const emit = defineEmits<{
  close: [];
  submit: [payload: BlacklistInput];
}>();

const type = ref<string>("ip");
const pattern = ref("");
const reason = ref("");
const duration = ref<string>("permanent");
const error = ref("");

const DURATION_OPTIONS = [
  { label: "1 小时", value: "60" },
  { label: "24 小时", value: "1440" },
  { label: "7 天", value: "10080" },
  { label: "30 天", value: "43200" },
  { label: "永久", value: "permanent" },
];

const typeOptions = computed(() =>
  (Object.keys(BLACKLIST_TYPE_META) as BlacklistType[]).map((key) => ({
    value: key,
    label: BLACKLIST_TYPE_META[key].label,
  })),
);

const currentMeta = computed(() => BLACKLIST_TYPE_META[type.value as BlacklistType]);

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      type.value = props.initialType ?? "ip";
      pattern.value = props.initialPattern ?? "";
      reason.value = props.initialReason ?? "";
      duration.value = "permanent";
      error.value = "";
    }
  },
);

watch([type, pattern], () => {
  if (error.value) error.value = "";
});

function handleSubmit() {
  if (props.submitting) return;
  if (!pattern.value.trim()) {
    error.value = "请输入要拦截的内容";
    return;
  }
  error.value = "";
  const expiresInMinutes = duration.value === "permanent" ? null : Number(duration.value);
  emit("submit", {
    type: type.value as BlacklistType,
    pattern: pattern.value.trim(),
    reason: reason.value.trim(),
    enabled: true,
    expiresInMinutes,
  });
}
</script>

<template>
  <UiDialog
    :open="open"
    title="添加黑名单规则"
    description="保存后立即生效"
    size="md"
    @update:open="(value) => !value && emit('close')"
  >
    <template #icon>
      <div
        class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-danger-soft text-danger"
      >
        <ShieldBan class="h-4 w-4" />
      </div>
    </template>

    <form id="quick-ban-form" class="space-y-4" @submit.prevent="handleSubmit">
      <div>
        <label class="st-label">规则类型</label>
        <UiSelect v-model="type" :options="typeOptions" aria-label="规则类型" />
        <p class="st-hint">{{ currentMeta.hint }}</p>
      </div>

      <div>
        <label class="st-label">要拦截的内容</label>
        <input
          v-model="pattern"
          type="text"
          :placeholder="currentMeta.placeholder"
          class="field mono"
          autofocus
        />
      </div>

      <div>
        <label class="st-label">拉黑时长</label>
        <div class="grid grid-cols-3 gap-1.5 sm:grid-cols-5">
          <UiButton
            v-for="opt in DURATION_OPTIONS"
            :key="opt.value"
            :variant="duration === opt.value ? 'soft' : 'quiet'"
            size="sm"
            block
            @click="duration = opt.value"
          >
            {{ opt.label }}
          </UiButton>
        </div>
      </div>

      <div>
        <label class="st-label">备注（可选）</label>
        <input
          v-model="reason"
          type="text"
          placeholder="例如 高频异常调用 / 未知订阅来源"
          class="field"
        />
      </div>

      <p
        v-if="error"
        class="rounded-field bg-danger-soft px-3 py-2 text-xs font-medium text-danger"
      >
        {{ error }}
      </p>

    </form>
    <template #footer>
      <UiButton variant="quiet" size="sm" :disabled="submitting" @click="emit('close')">
        取消
      </UiButton>
      <UiButton
        type="submit"
        form="quick-ban-form"
        variant="danger"
        size="sm"
        :loading="submitting"
      >
        <ShieldBan v-if="!submitting" class="h-3.5 w-3.5" />
        {{ submitting ? "提交中..." : "确认拉黑" }}
      </UiButton>
    </template>
  </UiDialog>
</template>
