<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  DEFAULT_REMOTE_CONFIG_TAG_PALETTE,
  normalizeHexColor,
  tagStyle,
  tagTextColor,
} from "@shared/remoteConfig";
import { Check, ChevronDown, Palette } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    palette?: string[];
    previewText?: string;
    label?: string;
  }>(),
  {
    palette: () => [...DEFAULT_REMOTE_CONFIG_TAG_PALETTE],
    previewText: "",
    label: "",
  },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
  (e: "edit-palette"): void;
}>();

const open = ref(false);
const hexFocused = ref(false);
const hexDraft = ref("");

const paletteColors = computed(() => {
  const seen = new Set<string>();
  const colors: string[] = [];
  for (const raw of props.palette ?? []) {
    const normalized = normalizeHexColor(raw);
    if (normalized && !seen.has(normalized)) {
      seen.add(normalized);
      colors.push(normalized);
    }
  }
  return colors.length ? colors : [...DEFAULT_REMOTE_CONFIG_TAG_PALETTE];
});

const currentColor = computed(
  () => normalizeHexColor(props.modelValue) ?? paletteColors.value[0] ?? "#2563eb",
);
const previewLabel = computed(() => props.previewText.trim() || t("标签预览"));
const triggerLabel = computed(() => props.label.trim() || t("标签颜色"));

function syncHexDraft() {
  hexDraft.value = currentColor.value.toUpperCase();
}

watch(
  () => currentColor.value,
  () => {
    if (!hexFocused.value) syncHexDraft();
  },
  { immediate: true },
);

watch(open, (value) => {
  if (value) syncHexDraft();
});

function selectPreset(color: string) {
  emit("update:modelValue", color);
  open.value = false;
}

function handleCustomInput(event: Event) {
  const normalized = normalizeHexColor((event.target as HTMLInputElement).value);
  if (normalized) emit("update:modelValue", normalized);
}

function handleHexInput(event: Event) {
  const input = event.target as HTMLInputElement;
  let value = input.value.trim().toUpperCase();
  if (!value.startsWith("#")) value = `#${value}`;
  value = value.slice(0, 7).replace(/[^#0-9A-F]/g, "");
  hexDraft.value = value;
  input.value = value;
  const normalized = normalizeHexColor(value);
  if (normalized) emit("update:modelValue", normalized);
}

function commitHex() {
  hexFocused.value = false;
  const normalized = normalizeHexColor(hexDraft.value);
  if (normalized) emit("update:modelValue", normalized);
  syncHexDraft();
}

function editPalette() {
  open.value = false;
  emit("edit-palette");
}
</script>

<template>
  <el-popover
    v-model:visible="open"
    trigger="click"
    placement="bottom-start"
    :width="240"
    :show-arrow="false"
    :offset="POPUP_OFFSET"
    popper-class="st-tag-color-popper"
    transition="el-zoom-in-top"
  >
    <template #reference>
      <button
        type="button"
        class="st-tag-color-trigger"
        :style="{ '--swatch-color': currentColor }"
        :aria-label="triggerLabel"
        :aria-expanded="open"
        :title="triggerLabel"
      >
        <span class="st-tag-color-trigger__dot" aria-hidden="true"></span>
        <ChevronDown class="st-tag-color-trigger__caret h-3 w-3" aria-hidden="true" />
      </button>
    </template>

    <div class="st-tag-color-pop">
      <div class="st-tag-color-pop__head">
        <span class="st-tag-color-pop__title">{{ t("标签颜色") }}</span>
        <span class="st-tag-color-preview" :style="tagStyle(currentColor)">{{ previewLabel }}</span>
      </div>

      <div class="st-tag-color-grid" role="group" :aria-label="t('预设颜色')">
        <button
          v-for="color in paletteColors"
          :key="color"
          type="button"
          class="st-tag-color-swatch"
          :class="{ 'is-selected': color === currentColor }"
          :style="{ '--swatch-color': color, '--swatch-ink': tagTextColor(color) }"
          :aria-label="t('使用颜色 {color}', { color })"
          :aria-pressed="color === currentColor"
          :title="color"
          @click="selectPreset(color)"
        >
          <Check
            v-if="color === currentColor"
            class="st-tag-color-swatch__check"
            aria-hidden="true"
          />
        </button>
      </div>

      <div class="st-tag-color-custom-row">
        <label
          class="st-tag-color-custom-pick"
          :style="{ '--swatch-color': currentColor }"
          :title="t('打开系统取色器')"
        >
          <input
            type="color"
            class="st-tag-color-native"
            :value="currentColor"
            :aria-label="t('自定义颜色')"
            @input="handleCustomInput"
          />
          <span class="st-tag-color-custom-pick__dot" aria-hidden="true"></span>
        </label>
        <span class="st-tag-color-custom-caption">{{ t("自定义") }}</span>
        <input
          class="st-tag-color-hex mono"
          :value="hexDraft"
          maxlength="7"
          :aria-label="t('自定义颜色十六进制值')"
          placeholder="#RRGGBB"
          spellcheck="false"
          autocomplete="off"
          @focus="hexFocused = true"
          @input="handleHexInput"
          @blur="commitHex"
          @keydown.enter.prevent="commitHex"
        />
      </div>

      <button type="button" class="st-tag-color-manage" @click="editPalette">
        <Palette class="h-3.5 w-3.5" aria-hidden="true" />
        {{ t("编辑预设色板") }}
      </button>
    </div>
  </el-popover>
</template>

<style scoped>
.st-tag-color-trigger {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 5px;
  width: 54px;
  height: 36px;
  padding: 0 8px 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  cursor: pointer;
  transition:
    border-color 120ms var(--st-ease),
    background-color 120ms var(--st-ease),
    box-shadow 120ms var(--st-ease);
}

.st-tag-color-trigger:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-tag-color-trigger__dot {
  display: block;
  flex: none;
  width: 20px;
  height: 20px;
  border-radius: 6px;
  background: var(--swatch-color);
  box-shadow:
    inset 0 0 0 1px rgba(15, 23, 42, 0.16),
    0 1px 2px rgba(15, 23, 42, 0.08);
}

.st-tag-color-trigger__caret {
  flex: none;
  width: 12px;
  height: 12px;
  opacity: 0.72;
}

.st-tag-color-pop {
  display: grid;
  gap: 12px;
  min-width: 0;
}

.st-tag-color-pop__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}

.st-tag-color-pop__title {
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 650;
  letter-spacing: 0.01em;
}

.st-tag-color-preview {
  display: inline-flex;
  align-items: center;
  max-width: 120px;
  height: 22px;
  padding: 0 9px;
  overflow: hidden;
  border-radius: 999px;
  font-family: var(--st-font-display);
  font-size: 11.5px;
  font-weight: 650;
  line-height: 1;
  letter-spacing: 0.01em;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-tag-color-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
}

.st-tag-color-swatch {
  position: relative;
  display: grid;
  place-items: center;
  width: 100%;
  aspect-ratio: 1;
  padding: 0;
  border: 0;
  border-radius: 11px;
  background: var(--swatch-color);
  color: var(--swatch-ink);
  cursor: pointer;
  box-shadow: inset 0 0 0 1px rgba(15, 23, 42, 0.12);
  transition:
    transform 120ms var(--st-ease),
    box-shadow 120ms var(--st-ease);
}

.st-tag-color-swatch:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}

.st-tag-color-swatch.is-selected {
  box-shadow:
    inset 0 0 0 1px rgba(15, 23, 42, 0.12),
    0 0 0 2px var(--st-bg),
    0 0 0 4px var(--st-brand);
}

.st-tag-color-swatch:active {
  transform: scale(0.94);
}

.st-tag-color-swatch__check {
  width: 18px;
  height: 18px;
  stroke-width: 3;
}

.st-tag-color-custom-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding-top: 12px;
  border-top: 1px solid var(--st-line);
}

.st-tag-color-custom-pick {
  position: relative;
  display: grid;
  flex: none;
  place-items: center;
  width: 38px;
  height: 38px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  cursor: pointer;
}

.st-tag-color-custom-pick:focus-within {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-tag-color-native {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  padding: 0;
  border: 0;
  opacity: 0;
  cursor: pointer;
}

.st-tag-color-custom-pick__dot {
  display: block;
  width: 22px;
  height: 22px;
  border-radius: 6px;
  background: var(--swatch-color);
  box-shadow: inset 0 0 0 1px rgba(15, 23, 42, 0.14);
}

.st-tag-color-custom-caption {
  flex: none;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 550;
}

.st-tag-color-hex {
  flex: 1 1 auto;
  width: 100%;
  min-width: 0;
  height: 38px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink);
  font-size: 12.5px;
  line-height: 36px;
  text-transform: uppercase;
}

.st-tag-color-hex:focus {
  border-color: var(--st-brand);
  outline: none;
  box-shadow: 0 0 0 2px var(--st-brand-soft);
}

.st-tag-color-manage {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 40px;
  padding: 0 10px;
  border: 1px solid transparent;
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 600;
  cursor: pointer;
  transition:
    background-color 120ms var(--st-ease),
    color 120ms var(--st-ease);
}

.st-tag-color-manage:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-tag-color-manage:active {
  background: var(--st-bg-sink);
}

@media (hover: hover) and (pointer: fine) {
  .st-tag-color-trigger:hover,
  .st-tag-color-trigger[aria-expanded="true"] {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }

  .st-tag-color-swatch:hover {
    transform: translateY(-1px);
  }

  .st-tag-color-manage:hover {
    background: var(--st-brand-soft);
    color: var(--st-brand-text);
  }
}

.st-tag-color-manage svg {
  width: 15px;
  height: 15px;
}

@media (max-width: 1023px) {
  .st-tag-color-trigger {
    width: 54px;
    height: 36px;
  }
}

@media (max-width: 639px) {
  .st-tag-color-trigger {
    width: 56px;
    height: 40px;
    padding: 0 9px 0 10px;
  }
  .st-tag-color-trigger__dot {
    width: 22px;
    height: 22px;
    border-radius: 7px;
  }
  .st-tag-color-trigger__caret {
    width: 13px;
    height: 13px;
  }
}

:global(.st-tag-color-popper.el-popper) {
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-3);
}
</style>
