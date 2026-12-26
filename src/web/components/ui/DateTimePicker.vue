<script setup lang="ts">
import { t, localeTag } from "@shared/i18n";
import { CalendarDate, today, getLocalTimeZone } from "@internationalized/date";
import type { DateValue as RekaDateValue } from "reka-ui/date";
import type { DateValue } from "@internationalized/date";
import {
  CalendarCell,
  CalendarCellTrigger,
  CalendarGrid,
  CalendarGridBody,
  CalendarGridHead,
  CalendarGridRow,
  CalendarHeadCell,
  CalendarHeader,
  CalendarHeading,
  CalendarNext,
  CalendarPrev,
  CalendarRoot,
  PopoverContent,
  PopoverPortal,
  PopoverRoot,
  PopoverTrigger,
  SelectContent,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectPortal,
  SelectRoot,
  SelectTrigger,
  SelectValue,
  SelectViewport,
} from "reka-ui";
import { CalendarDays, Check, ChevronDown, ChevronLeft, ChevronRight, X } from "lucide-vue-next";
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { formatFullTime } from "../../format";
import { POPUP_OFFSET } from "../../popupOffset";

const props = withDefaults(
  defineProps<{
    modelValue: number | null;
    ariaLabel?: string;
    placeholder?: string;
    disabled?: boolean;
  }>(),
  { ariaLabel: "", placeholder: "", disabled: false },
);

const emit = defineEmits<{
  (e: "update:modelValue", value: number | null): void;
}>();

const open = ref(false);
const draftDate = ref<CalendarDate>(today(getLocalTimeZone()));
const draftHour = ref(0);
const draftMinute = ref(0);

function onCaptureEscape(event: KeyboardEvent): void {
  if (event.key !== "Escape" || !open.value) return;
  event.preventDefault();
  event.stopPropagation();
  open.value = false;
}

watch(open, (isOpen) => {
  if (typeof document === "undefined") return;
  if (isOpen) {
    document.addEventListener("keydown", onCaptureEscape, true);
  } else {
    document.removeEventListener("keydown", onCaptureEscape, true);
  }
});

onBeforeUnmount(() => {
  if (typeof document !== "undefined") {
    document.removeEventListener("keydown", onCaptureEscape, true);
  }
});

const hours = Array.from({ length: 24 }, (_value, index) => index);
const minutes = Array.from({ length: 60 }, (_value, index) => index);

const displayText = computed(() =>
  props.modelValue === null ? "" : formatFullTime(props.modelValue),
);
const triggerLabel = computed(() => props.ariaLabel || t("选择时间"));
const placeholderText = computed(() => props.placeholder || t("选择时间"));
const hourValue = computed(() => String(draftHour.value));
const minuteValue = computed(() => String(draftMinute.value));
// CalendarDate 与 Reka 内部 DateValue 来自不同声明入口，这里统一为其期望的类型。
const calendarValue = computed(() => draftDate.value as unknown as RekaDateValue);

function pad(value: number): string {
  return String(value).padStart(2, "0");
}

function syncDraft(): void {
  const base = props.modelValue ?? Date.now();
  const date = new Date(base);
  draftDate.value = new CalendarDate(date.getFullYear(), date.getMonth() + 1, date.getDate());
  draftHour.value = date.getHours();
  draftMinute.value = date.getMinutes();
}

function handleOpenChange(value: boolean): void {
  if (props.disabled) return;
  open.value = value;
  if (value) syncDraft();
}

function onDateChange(value: DateValue | undefined): void {
  if (!value) return;
  draftDate.value = new CalendarDate(value.year, value.month, value.day);
}

function setHour(value: unknown): void {
  const next = Number(value);
  if (Number.isFinite(next) && next >= 0 && next <= 23) draftHour.value = next;
}

function setMinute(value: unknown): void {
  const next = Number(value);
  if (Number.isFinite(next) && next >= 0 && next <= 59) draftMinute.value = next;
}

function confirm(): void {
  const date = draftDate.value;
  emit(
    "update:modelValue",
    new Date(date.year, date.month - 1, date.day, draftHour.value, draftMinute.value, 0, 0).getTime(),
  );
  open.value = false;
}

function setNow(): void {
  const now = new Date();
  draftDate.value = new CalendarDate(now.getFullYear(), now.getMonth() + 1, now.getDate());
  draftHour.value = now.getHours();
  draftMinute.value = now.getMinutes();
}

function clear(): void {
  emit("update:modelValue", null);
  open.value = false;
}
</script>

<template>
  <div class="st-dtp">
    <PopoverRoot :open="open" @update:open="handleOpenChange">
      <PopoverTrigger as-child>
        <button
          type="button"
          class="st-dtp-trigger"
          :class="{ 'is-placeholder': !displayText }"
          :disabled="disabled"
          :aria-label="triggerLabel"
        >
          <CalendarDays class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span class="st-dtp-text">{{ displayText || placeholderText }}</span>
          <ChevronDown class="h-3.5 w-3.5 shrink-0 opacity-60" aria-hidden="true" />
        </button>
      </PopoverTrigger>
      <PopoverPortal>
        <PopoverContent
          class="st-dtp-popover"
          align="start"
          :side-offset="POPUP_OFFSET"
          :collision-padding="8"
          :style="{ zIndex: 4000 }"
          @open-auto-focus.prevent
        >
          <CalendarRoot
            :model-value="calendarValue"
            :week-starts-on="1"
            :locale="localeTag()"
            :calendar-label="t('选择日期')"
            weekday-format="short"
            :initial-focus="false"
            class="st-dtp-calendar"
            @update:model-value="onDateChange"
          >
            <template #default="{ weekDays, grid }">
              <CalendarHeader class="st-dtp-head">
                <CalendarPrev class="st-dtp-nav" :aria-label="t('上一月')">
                  <ChevronLeft class="h-3.5 w-3.5" />
                </CalendarPrev>
                <CalendarHeading v-slot="{ headingValue }" class="st-dtp-heading">
                  {{ headingValue }}
                </CalendarHeading>
                <CalendarNext class="st-dtp-nav" :aria-label="t('下一月')">
                  <ChevronRight class="h-3.5 w-3.5" />
                </CalendarNext>
              </CalendarHeader>
              <CalendarGrid v-for="month in grid" :key="month.value.toString()" class="st-dtp-grid">
                <CalendarGridHead>
                  <CalendarGridRow>
                    <CalendarHeadCell v-for="day in weekDays" :key="day" class="st-dtp-weekday">
                      {{ day }}
                    </CalendarHeadCell>
                  </CalendarGridRow>
                </CalendarGridHead>
                <CalendarGridBody>
                  <CalendarGridRow v-for="week in month.rows" :key="week[0]?.toString()">
                    <CalendarCell v-for="day in week" :key="day.toString()" :date="day">
                      <CalendarCellTrigger :day="day" :month="month.value" class="st-dtp-day" />
                    </CalendarCell>
                  </CalendarGridRow>
                </CalendarGridBody>
              </CalendarGrid>
            </template>
          </CalendarRoot>

          <div class="st-dtp-time">
            <span class="st-dtp-time-label">{{ t("时间") }}</span>
            <SelectRoot :model-value="hourValue" @update:model-value="setHour">
              <SelectTrigger class="st-dtp-select" :aria-label="t('小时')">
                <SelectValue />
                <ChevronDown class="h-3 w-3 opacity-60" aria-hidden="true" />
              </SelectTrigger>
              <SelectPortal>
                <SelectContent
                  class="st-dtp-menu"
                  position="popper"
                  :side-offset="POPUP_OFFSET"
                  :style="{ zIndex: 4100 }"
                >
                  <SelectViewport>
                    <SelectItem v-for="hour in hours" :key="hour" :value="String(hour)" class="st-dtp-option">
                      <SelectItemText>{{ pad(hour) }}</SelectItemText>
                      <SelectItemIndicator><Check class="h-3 w-3" /></SelectItemIndicator>
                    </SelectItem>
                  </SelectViewport>
                </SelectContent>
              </SelectPortal>
            </SelectRoot>
            <span class="st-dtp-colon">:</span>
            <SelectRoot :model-value="minuteValue" @update:model-value="setMinute">
              <SelectTrigger class="st-dtp-select" :aria-label="t('分钟')">
                <SelectValue />
                <ChevronDown class="h-3 w-3 opacity-60" aria-hidden="true" />
              </SelectTrigger>
              <SelectPortal>
                <SelectContent
                  class="st-dtp-menu"
                  position="popper"
                  :side-offset="POPUP_OFFSET"
                  :style="{ zIndex: 4100 }"
                >
                  <SelectViewport>
                    <SelectItem
                      v-for="minute in minutes"
                      :key="minute"
                      :value="String(minute)"
                      class="st-dtp-option"
                    >
                      <SelectItemText>{{ pad(minute) }}</SelectItemText>
                      <SelectItemIndicator><Check class="h-3 w-3" /></SelectItemIndicator>
                    </SelectItem>
                  </SelectViewport>
                </SelectContent>
              </SelectPortal>
            </SelectRoot>
          </div>

          <div class="st-dtp-foot">
            <button type="button" class="st-dtp-link" @click="clear">{{ t("清除") }}</button>
            <div class="st-dtp-foot-right">
              <button type="button" class="st-dtp-link" @click="setNow">{{ t("此刻") }}</button>
              <button type="button" class="st-dtp-link" @click="open = false">{{ t("取消") }}</button>
              <button type="button" class="st-dtp-confirm" @click="confirm">{{ t("确定") }}</button>
            </div>
          </div>
        </PopoverContent>
      </PopoverPortal>
    </PopoverRoot>
    <button
      v-if="modelValue !== null && !disabled"
      type="button"
      class="st-dtp-clear"
      :aria-label="t('清除时间')"
      :title="t('清除时间')"
      @click="clear"
    >
      <X class="h-3 w-3" />
    </button>
  </div>
</template>

<style>
/* 这些类名只属于本组件；弹层由 Reka Teleport 到 body，scoped 样式不会生效。 */
.st-dtp,
.st-dtp *,
.st-dtp-popover,
.st-dtp-popover * {
  box-sizing: border-box;
}

.st-dtp {
  position: relative;
  width: 100%;
}

.st-dtp-trigger {
  display: flex;
  align-items: center;
  gap: 7px;
  width: 100%;
  min-height: 32px;
  padding: 0 30px 0 10px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg);
  color: var(--st-ink);
  font: inherit;
  font-size: 12px;
  text-align: left;
  cursor: pointer;
  transition:
    border-color 0.18s var(--st-ease),
    box-shadow 0.18s var(--st-ease);
}

.st-dtp-trigger.is-placeholder {
  color: var(--st-ink-3);
}

.st-dtp-trigger:hover:not(:disabled) {
  border-color: color-mix(in srgb, var(--st-brand) 46%, var(--st-line));
}

.st-dtp-trigger:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-dtp-trigger:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.st-dtp-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.st-dtp-clear {
  position: absolute;
  top: 50%;
  right: 5px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  transform: translateY(-50%);
}

.st-dtp-clear:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-dtp-popover {
  width: 286px;
  max-width: calc(100vw - 16px);
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-3);
}

.st-dtp-head {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 6px;
}

.st-dtp-heading {
  flex: 1 1 auto;
  font-size: 12.5px;
  font-weight: 650;
  text-align: center;
  color: var(--st-ink);
}

.st-dtp-nav {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  cursor: pointer;
}

.st-dtp-nav:hover:not([data-disabled]) {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-dtp-nav[data-disabled] {
  opacity: 0.35;
  cursor: not-allowed;
}

.st-dtp-grid {
  width: 100%;
  border-collapse: separate;
  border-spacing: 0;
  table-layout: fixed;
}

.st-dtp-weekday {
  padding: 2px 0 4px;
  font-size: 10.5px;
  font-weight: 500;
  color: var(--st-ink-3);
  text-align: center;
}

.st-dtp-day {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 28px;
  margin: 1px auto;
  border-radius: 7px;
  color: var(--st-ink-2);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
  user-select: none;
}

.st-dtp-day:hover:not([data-disabled]) {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-dtp-day[data-today] {
  color: var(--st-brand);
  font-weight: 650;
}

.st-dtp-day[data-selected] {
  background: var(--st-brand);
  color: #fff;
  font-weight: 600;
}

.st-dtp-day[data-outside-view] {
  color: var(--st-ink-3);
  opacity: 0.5;
}

.st-dtp-day[data-disabled] {
  opacity: 0.35;
  cursor: not-allowed;
}

.st-dtp-time {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--st-line);
}

.st-dtp-time-label {
  margin-right: auto;
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.st-dtp-select {
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: 4px;
  min-width: 58px;
  height: 30px;
  padding: 0 7px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink);
  font: inherit;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}

.st-dtp-select:hover {
  border-color: color-mix(in srgb, var(--st-brand) 46%, var(--st-line));
}

.st-dtp-select:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-dtp-colon {
  color: var(--st-ink-3);
}

.st-dtp-menu {
  max-height: 208px;
  padding: 4px;
  overflow-y: auto;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-3);
}

.st-dtp-option {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 28px;
  padding: 0 8px;
  border-radius: 7px;
  color: var(--st-ink-2);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
  outline: none;
}

.st-dtp-option[data-highlighted] {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-dtp-option[data-state="checked"] {
  color: var(--st-brand);
}

.st-dtp-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--st-line);
}

.st-dtp-foot-right {
  display: flex;
  align-items: center;
  gap: 4px;
}

.st-dtp-link {
  min-height: 26px;
  padding: 0 6px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11.5px;
  cursor: pointer;
}

.st-dtp-link:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-dtp-confirm {
  min-height: 26px;
  padding: 0 10px;
  border: 0;
  border-radius: 7px;
  background: var(--st-brand);
  color: #fff;
  font: inherit;
  font-size: 11.5px;
  font-weight: 600;
  cursor: pointer;
}

.st-dtp-confirm:hover {
  background: var(--st-brand-text);
}

@media (max-width: 639px) {
  .st-dtp-day {
    width: 34px;
    height: 30px;
  }

  .st-dtp-select {
    height: 32px;
  }
}
</style>
