<script setup lang="ts">
withDefaults(
  defineProps<{
    clickable?: boolean;
    active?: boolean;
    compact?: boolean;
    ariaLabel?: string;
  }>(),
  {
    clickable: false,
    active: false,
    compact: false,
    ariaLabel: undefined,
  },
);

const emit = defineEmits<{
  (e: "click"): void;
}>();
</script>

<template>
  <article class="st-mcard" :class="{ 'is-active': active, 'is-compact': compact }">
    <component
      :is="clickable ? 'button' : 'div'"
      class="st-mcard__main"
      :type="clickable ? 'button' : undefined"
      :aria-label="clickable ? ariaLabel : undefined"
      :aria-current="clickable && active ? 'true' : undefined"
      @click="clickable && emit('click')"
    >
      <div class="st-mcard__top">
        <div class="st-mcard__head">
          <div class="st-mcard__title"><slot name="title" /></div>
          <div v-if="$slots.subtitle" class="st-mcard__subtitle"><slot name="subtitle" /></div>
        </div>
        <div v-if="$slots.aside" class="st-mcard__aside"><slot name="aside" /></div>
      </div>
      <div v-if="$slots.default" class="st-mcard__body"><slot /></div>
    </component>
    <footer v-if="$slots.footer" class="st-mcard__footer"><slot name="footer" /></footer>
  </article>
</template>

<style scoped>
.st-mcard {
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background: var(--st-bg);
  box-shadow: 0 1px 2px rgba(15, 23, 42, 0.04);
  transition:
    border-color 140ms var(--st-ease),
    box-shadow 140ms var(--st-ease),
    background-color 140ms var(--st-ease);
}

.st-mcard.is-active {
  border-color: var(--st-brand-line);
  box-shadow: 0 0 0 2px var(--st-brand-soft);
}

.st-mcard__main {
  display: block;
  width: 100%;
  min-width: 0;
  padding: 14px 14px 12px;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
}

button.st-mcard__main {
  cursor: pointer;
  -webkit-tap-highlight-color: transparent;
  transition: background-color 140ms var(--st-ease);
}

button.st-mcard__main:active {
  background: var(--st-bg-soft);
}

button.st-mcard__main:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
  border-radius: 13px;
}

.st-mcard__top {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
  min-width: 0;
}

.st-mcard__head {
  flex: 1 1 auto;
  min-width: 0;
}

.st-mcard__title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
  color: var(--st-ink);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
}

.st-mcard__subtitle {
  margin-top: 4px;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-mcard__aside {
  display: flex;
  flex: none;
  align-items: center;
  gap: 2px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
  white-space: nowrap;
}

.st-mcard__body {
  display: grid;
  gap: 8px;
  min-width: 0;
  margin-top: 8px;
}

.st-mcard__footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 50px;
  padding: 6px 12px 6px 14px;
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 62%, var(--st-bg));
}

.st-mcard.is-compact .st-mcard__main {
  padding: 12px;
}

.st-mcard.is-compact .st-mcard__title {
  font-size: 13px;
}

.st-mcard.is-compact .st-mcard__body {
  gap: 7px;
  margin-top: 7px;
}

.st-mcard.is-compact .st-mcard__footer {
  min-height: 46px;
  padding: 6px 10px 6px 12px;
}

@media (hover: hover) and (pointer: fine) {
  button.st-mcard__main:hover {
    background: color-mix(in srgb, var(--st-brand) 3%, var(--st-bg));
  }
}
</style>

<style>
.st-mcard-actions {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
}

.st-mcard-actions--end {
  margin-left: auto;
}

.st-mcard-foot-left {
  display: flex;
  flex: 1 1 auto;
  align-items: center;
  gap: 8px;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.4;
}

.st-mcard-meta {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 12px;
  min-width: 0;
}

.st-mcard-meta--3 {
  grid-template-columns: repeat(3, minmax(0, 1fr));
}

.st-mcard-meta__item {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.st-mcard-meta__label {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.35;
}

.st-mcard-meta__value {
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 550;
  line-height: 1.4;
}

.st-mcard-meta__value.text-ok {
  color: var(--st-ok);
}

.st-mcard-meta__value.text-warn {
  color: var(--st-warn);
}

.st-mcard-meta__value.text-danger {
  color: var(--st-danger);
}

.st-mcard-meta__value.text-brand-text {
  color: var(--st-brand-text);
}

.st-mcard-url {
  display: block;
  min-width: 0;
  overflow: hidden;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.5;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-mcard-request {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.st-mcard-method {
  flex: none;
  padding: 1px 5px;
  border-radius: 5px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 650;
  line-height: 1.5;
}

.st-mcard-primary {
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 13.5px;
  font-weight: 650;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

.st-mcard-progress {
  display: grid;
  gap: 6px;
  min-width: 0;
}

.st-mcard-progress__head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}

.st-mcard-progress__track {
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg-sink);
}

.st-mcard-progress__bar {
  display: block;
  height: 100%;
  border-radius: 999px;
}
</style>
