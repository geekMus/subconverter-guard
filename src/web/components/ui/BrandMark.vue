<script setup lang="ts">
import { computed } from "vue";
import { branding, defaultBrandIcon } from "../../branding";

const props = withDefaults(
  defineProps<{
    size?: "sm" | "md" | "lg" | "xl" | "2xl";
    /** 传入时按草稿预览（空字符串回退默认图标）；不传时跟随全局品牌设置 */
    icon?: string;
  }>(),
  { size: "md" },
);

const src = computed(() =>
  props.icon !== undefined ? props.icon || defaultBrandIcon : branding.icon || defaultBrandIcon,
);

const usingDefault = computed(() => {
  const value = props.icon !== undefined ? props.icon : branding.icon;
  return !value || value === defaultBrandIcon;
});
</script>

<template>
  <span
    class="st-brand-mark"
    :class="[`st-brand-mark--${size}`, { 'st-brand-mark--default': usingDefault }]"
    aria-hidden="true"
  >
    <img :src="src" alt="" draggable="false" />
  </span>
</template>
