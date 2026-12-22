<script setup lang="ts">
import type { BlacklistInput, BlacklistType } from "@shared/types";
import { ShieldBan } from "lucide-vue-next";
import { computed, nextTick, ref, watch } from "vue";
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
    serverError?: string;
  }>(),
  { submitting: false, serverError: "" },
);

const emit = defineEmits<{
  close: [];
  submit: [payload: BlacklistInput];
  clearError: [];
}>();

const type = ref<string>("ip");
const pattern = ref("");
const reason = ref("");
const duration = ref<string>("permanent");
const localError = ref("");
const displayError = computed(() => localError.value || props.serverError.trim());
const patternRef = ref<{ focus: () => void } | null>(null);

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
      localError.value = "";
    }
  },
);

watch([type, pattern], () => {
  if (localError.value) localError.value = "";
  if (props.serverError) emit("clearError");
});

watch(
  () => props.serverError,
  async (message) => {
    if (!message) return;
    await nextTick();
    patternRef.value?.focus();
  },
);

async function handleSubmit() {
  if (props.submitting) return;
  if (!pattern.value.trim()) {
    localError.value = "请填写要拦截的内容";
    await nextTick();
    patternRef.value?.focus();
    return;
  }
  localError.value = "";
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

    <form id="quick-ban-form" class="space-y-4" @submit.prevent="handleSubmit">
      <div>
        <label class="st-label st-label--required">规则类型</label>
        <UiSelect v-model="type" :options="typeOptions" aria-label="规则类型" />
        <p class="st-hint">{{ currentMeta.hint }}</p>
      </div>

      <div>
        <label class="st-label st-label--required" for="quick-ban-pattern">要拦截的内容</label>
        <el-input
          id="quick-ban-pattern"
          ref="patternRef"
          v-model="pattern"
          :placeholder="currentMeta.placeholder"
          class="mono"
          :class="{ 'st-field-invalid': Boolean(displayError) }"
          :aria-invalid="Boolean(displayError)"
          autofocus
        />
        <p v-if="displayError" class="st-field-error" role="alert">{{ displayError }}</p>
      </div>

      <div>
        <label class="st-label st-label--required">有效期</label>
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
        <label class="st-label">备注</label>
        <el-input
          v-model="reason"
          aria-label="备注"
          placeholder="例如 高频异常调用 / 未知订阅来源"
        />
      </div>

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
        {{ submitting ? "提交中..." : "确认添加" }}
      </UiButton>
    </template>
  </UiDialog>
</template>
