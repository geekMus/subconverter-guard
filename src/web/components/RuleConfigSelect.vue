<script setup lang="ts">
import { computed } from "vue";
import { internalRuleId, sameRuleConfigUrl, tagStyle } from "@shared/remoteConfig";
import type { RemoteConfigItem, RemoteConfigTag } from "@shared/types";
import { t } from "@shared/i18n";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    items: RemoteConfigItem[];
    placeholder?: string;
    ariaLabel?: string;
    disabled?: boolean;
  }>(),
  {
    placeholder: "",
    ariaLabel: "",
    disabled: false,
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
}>();

const groups = computed(() => {
  const list: { label: string; options: { label: string; value: string; tags?: RemoteConfigTag[] }[] }[] = [];
  const index = new Map<string, number>();
  for (const item of props.items) {
    const groupLabel = item.group.trim() || t("未分组");
    let at = index.get(groupLabel);
    if (at === undefined) {
      at = list.length;
      index.set(groupLabel, at);
      list.push({ label: groupLabel, options: [] });
    }
    list[at]!.options.push({ label: item.label, value: item.url, tags: item.tags });
  }
  return list;
});

const tagMap = computed(() => {
  const map = new Map<string, RemoteConfigTag[]>();
  for (const item of props.items) {
    if (item.tags?.length) map.set(item.url, item.tags);
  }
  return map;
});

const customValue = computed(() => {
  const value = props.modelValue.trim();
  if (!value) return "";
  return props.items.some((item) => sameRuleConfigUrl(item.url, value)) ? "" : value;
});

function displayLabelForValue(value: string): string {
  const id = internalRuleId(value);
  return id ? t("内部规则引用 · {id}", { id }) : value;
}

function tagsFor(url: string): RemoteConfigTag[] {
  const trimmed = (url ?? "").trim();
  if (!trimmed) return [];
  const exact = tagMap.value.get(trimmed);
  if (exact) return exact;
  const matched = props.items.find((item) => sameRuleConfigUrl(item.url, trimmed));
  return matched?.tags ?? [];
}

function selectedValueModel(value: string): string {
  const trimmed = (value ?? "").trim();
  if (!trimmed) return "";
  const matched = props.items.find((item) => sameRuleConfigUrl(item.url, trimmed));
  return matched ? matched.url : value;
}

function onUpdate(value: string | number | boolean) {
  emit("update:modelValue", String(value ?? ""));
}
</script>

<template>
  <el-select
    :model-value="selectedValueModel(modelValue)"
    class="st-rule-select"
    popper-class="st-rule-popper"
    fit-input-width
    filterable
    allow-create
    default-first-option
    :disabled="disabled"
    :placeholder="placeholder"
    :aria-label="ariaLabel"
    @update:model-value="onUpdate"
  >
    <template #label="{ label, value }">
      <span class="st-rule-selected">
        <span class="st-rule-selected__label">{{ label }}</span>
        <span v-if="tagsFor(value).length" class="st-rule-tags">
          <span
            v-for="tag in tagsFor(value)"
            :key="tag.text"
            class="st-rule-tag"
            :style="tagStyle(tag.color)"
          >
            {{ tag.text }}
          </span>
        </span>
      </span>
    </template>
    <el-option v-if="customValue" :label="displayLabelForValue(customValue)" :value="customValue">
      <span class="st-rule-option">
        <span class="st-rule-option__label" :class="{ mono: !internalRuleId(customValue) }">{{ displayLabelForValue(customValue) }}</span>
        <span class="st-rule-tag st-rule-tag--plain">{{ t("自定义规则") }}</span>
      </span>
    </el-option>
    <el-option-group v-for="group in groups" :key="group.label" :label="group.label">
      <el-option
        v-for="item in group.options"
        :key="item.value"
        :label="item.label"
        :value="item.value"
      >
        <span class="st-rule-option">
          <span class="st-rule-option__label">{{ item.label }}</span>
          <span v-if="item.tags?.length" class="st-rule-tags">
            <span
              v-for="tag in item.tags"
              :key="tag.text"
              class="st-rule-tag"
              :style="tagStyle(tag.color)"
            >
              {{ tag.text }}
            </span>
          </span>
        </span>
      </el-option>
    </el-option-group>
  </el-select>
</template>

<style scoped>
.st-rule-select {
  width: 100%;
}

.st-rule-select :deep(.el-select__selected-item) {
  min-width: 0;
}

.st-rule-option {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  min-width: 0;
}

.st-rule-option__label {
  min-width: 0;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-rule-selected {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  width: 100%;
}

.st-rule-selected__label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
