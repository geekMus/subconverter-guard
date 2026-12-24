<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  ArrowLeftRight,
  Check,
  CircleDashed,
  Database,
  LockKeyhole,
  Pause,
  Play,
  RotateCcw,
  Server,
  ShieldCheck,
  Unplug,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, shallowRef } from "vue";
import UiButton from "./ui/UiButton.vue";

type DemoStage = {
  key: string;
  label: string;
  description: string;
  position: number;
  direction: "out" | "return" | "idle";
};

const stages = computed<DemoStage[]>(() => [
  {
    key: "fetch",
    label: t("拉取真实订阅"),
    description: t("真实订阅由网关拉取，转换后端尚未接触数据。"),
    position: 0,
    direction: "idle",
  },
  {
    key: "mask",
    label: t("替换敏感字段"),
    description: t("网关用临时假值替换主机、UUID 与凭据，并在内存中保留映射。"),
    position: 28,
    direction: "out",
  },
  {
    key: "convert",
    label: t("后端转换假订阅"),
    description: t("转换后端只接收假订阅，无法看到真实节点字段。"),
    position: 58,
    direction: "out",
  },
  {
    key: "return",
    label: t("结果回到网关"),
    description: t("转换结果通过一次性回调返回网关，再由网关处理。"),
    position: 30,
    direction: "return",
  },
  {
    key: "restore",
    label: t("还原、校验并清理"),
    description: t("网关本地还原真实字段、检查假值残留，随后清除临时映射。"),
    position: 0,
    direction: "return",
  },
]);

const stageIndex = shallowRef(0);
const playing = shallowRef(false);
let timer: ReturnType<typeof setInterval> | null = null;
const currentStage = computed(() => stages.value[stageIndex.value] ?? stages.value[0]!);
const isComplete = computed(() => stageIndex.value === stages.value.length - 1);
const currentStep = computed(() => stageIndex.value + 1);
const flowStyle = computed(() => ({
  "--flow-position": currentStage.value.position + "%",
  "--flow-scale": String(currentStage.value.position / 100),
}));
const showReal = computed(() => stageIndex.value === 0);
const showFake = computed(() => stageIndex.value >= 1 && stageIndex.value <= 3);
const showBackend = computed(() => stageIndex.value >= 2);
const showRestored = computed(() => stageIndex.value >= 4);

function stop() {
  playing.value = false;
  if (timer) {
    clearInterval(timer);
    timer = null;
  }
}

function advance() {
  if (stageIndex.value >= stages.value.length - 1) {
    stop();
    return;
  }
  stageIndex.value += 1;
  if (stageIndex.value >= stages.value.length - 1) stop();
}

function play() {
  if (isComplete.value) stageIndex.value = 0;
  if (playing.value) return;
  playing.value = true;
  timer = setInterval(advance, 1750);
}

function pause() {
  stop();
}

function previous() {
  stop();
  stageIndex.value = Math.max(0, stageIndex.value - 1);
}

function next() {
  stop();
  advance();
}

function restart() {
  stop();
  stageIndex.value = 0;
}

onBeforeUnmount(stop);
</script>

<template>
  <section class="nm-flow-demo" :style="flowStyle" :aria-label="t('脱敏流程动画演示')">
    <div class="nm-flow-demo-head">
      <div class="nm-flow-demo-title-wrap">
        <span class="nm-flow-demo-demo-badge"><CircleDashed class="h-3 w-3" /> {{ t("合成数据演示") }}</span>
        <h3 class="nm-flow-demo-title">{{ t("真实值留在网关，后端只转换假数据") }}</h3>
        <p class="nm-flow-demo-subtitle">{{ t("演示值为虚构样例，不代表任何真实节点或凭据。") }}</p>
      </div>
      <span class="nm-flow-demo-step mono">{{ t("步骤 {current} / {total}", { current: currentStep, total: stages.length }) }}</span>
    </div>

    <div class="nm-flow-stage-strip" role="list" :aria-label="t('脱敏处理阶段')">
      <div
        v-for="(step, index) in stages"
        :key="step.key"
        class="nm-flow-stage"
        :class="{ 'is-done': index < stageIndex, 'is-active': index === stageIndex }"
        role="listitem"
        :aria-current="index === stageIndex ? 'step' : undefined"
      >
        <span class="nm-flow-stage-index">
          <Check v-if="index < stageIndex" class="h-3 w-3" />
          <span v-else>{{ index + 1 }}</span>
        </span>
        <span class="nm-flow-stage-label">{{ step.label }}</span>
      </div>
    </div>

    <div class="nm-flow-track" :class="'is-' + currentStage.direction" aria-hidden="true">
      <div class="nm-flow-track-line"><span class="nm-flow-track-fill"></span></div>
      <span class="nm-flow-packet"><ArrowLeftRight class="h-3.5 w-3.5" /></span>
      <span class="nm-flow-track-caption nm-flow-track-caption--gateway">{{ t("网关") }}</span>
      <span class="nm-flow-track-caption nm-flow-track-caption--backend">{{ t("转换后端") }}</span>
    </div>

    <div class="nm-flow-lanes">
      <article class="nm-flow-lane nm-flow-lane--gateway" :class="{ 'is-active': currentStage.key === 'fetch' || currentStage.key === 'mask' || currentStage.key === 'restore' }">
        <header class="nm-flow-lane-head">
          <span class="nm-flow-lane-icon"><ShieldCheck class="h-4 w-4" /></span>
          <span class="nm-flow-lane-title">{{ t("Subgate 网关") }}</span>
          <span class="nm-flow-lane-state">{{ showRestored ? t("本地还原") : t("受信任区域") }}</span>
        </header>
        <div class="nm-flow-code" aria-live="polite">
          <template v-if="showReal">
            <p class="nm-flow-code-caption">{{ t("拉取的合成订阅") }}</p>
            <code>server: hk-demo.example.invalid</code>
            <code>uuid: 00000000-0000-4000-8000-demo00000001</code>
            <code>credential: demo-secret-••••</code>
          </template>
          <template v-else-if="showRestored">
            <p class="nm-flow-code-caption">{{ t("返回客户端的安全预览") }}</p>
            <code class="is-restored">server: h•••••••••••••••••••</code>
            <code class="is-restored">uuid: 0•••••••••••••••••••</code>
            <code class="is-restored">credential: d•••••••••••••••••</code>
            <span class="nm-flow-safe-note"><LockKeyhole class="h-3 w-3" /> {{ t("完整真实值不会显示在演示中") }}</span>
          </template>
          <template v-else>
            <p class="nm-flow-code-caption">{{ t("发往后端的假订阅") }}</p>
            <code class="is-masked">server: sgm-demo.example.invalid</code>
            <code class="is-masked">uuid: fake-uuid-7f2a••••</code>
            <code class="is-masked">credential: demo-fake-••••</code>
          </template>
        </div>
        <div v-if="stageIndex >= 1" class="nm-flow-memory"><Database class="h-3.5 w-3.5" /> {{ showRestored ? t("临时映射已清理") : t("原值映射仅暂存内存") }}</div>
      </article>

      <article class="nm-flow-lane nm-flow-lane--backend" :class="{ 'is-active': showBackend && !showRestored }">
        <header class="nm-flow-lane-head">
          <span class="nm-flow-lane-icon"><Server class="h-4 w-4" /></span>
          <span class="nm-flow-lane-title">{{ t("转换后端") }}</span>
          <span class="nm-flow-lane-state">{{ showBackend && !showRestored ? t("仅接触假值") : t("未接触真实值") }}</span>
        </header>
        <div class="nm-flow-code" aria-live="polite">
          <template v-if="showBackend && !showRestored">
            <p class="nm-flow-code-caption">{{ t("后端收到") }}</p>
            <code class="is-masked">server: sgm-demo.example.invalid</code>
            <code class="is-masked">uuid: fake-uuid-7f2a••••</code>
            <code class="is-masked">credential: demo-fake-••••</code>
          </template>
          <template v-else>
            <p class="nm-flow-backend-idle"><Unplug class="h-4 w-4" /> {{ t("等待假订阅") }}</p>
            <span class="nm-flow-safe-note">{{ t("真实主机、UUID 与凭据从未发送到这里") }}</span>
          </template>
        </div>
        <div class="nm-flow-memory"><LockKeyhole class="h-3.5 w-3.5" /> {{ t("临时请求结束即销毁") }}</div>
      </article>
    </div>

    <div class="nm-flow-current" role="status" aria-live="polite">
      <span class="nm-flow-current-dot" :class="{ 'is-playing': playing }"></span>
      <div class="nm-flow-current-copy">
        <strong>{{ currentStage.label }}</strong>
        <span>{{ currentStage.description }}</span>
      </div>
    </div>

    <div class="nm-flow-controls" role="group" :aria-label="t('动画控制')">
      <div class="nm-flow-controls-main">
        <UiButton v-if="!playing" variant="primary" size="sm" @click="play"><Play class="h-3.5 w-3.5" /> {{ isComplete ? t("重新播放") : t("播放演示") }}</UiButton>
        <UiButton v-else variant="primary" size="sm" @click="pause"><Pause class="h-3.5 w-3.5" /> {{ t("暂停") }}</UiButton>
        <UiButton variant="quiet" size="sm" :disabled="stageIndex === 0" @click="previous">{{ t("上一步") }}</UiButton>
        <UiButton variant="quiet" size="sm" :disabled="isComplete" @click="next">{{ t("下一步") }}</UiButton>
      </div>
      <UiButton class="nm-flow-restart" variant="quiet" size="sm" @click="restart"><RotateCcw class="h-3.5 w-3.5" /> {{ t("重置演示") }}</UiButton>
    </div>
  </section>
</template>

<style scoped>
.nm-flow-demo {
  --flow-accent: var(--st-brand);
  display: grid;
  gap: 13px;
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background:
    radial-gradient(circle at 0% 0%, color-mix(in srgb, var(--st-brand-soft) 65%, transparent), transparent 42%),
    var(--st-bg-soft);
}
.nm-flow-demo-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px 14px;
}
.nm-flow-demo-title-wrap { min-width: 0; }
.nm-flow-demo-demo-badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 7px;
  border: 1px solid var(--st-brand-line);
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10px;
  font-weight: 650;
}
.nm-flow-demo-title {
  margin: 5px 0 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
}
.nm-flow-demo-subtitle {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.45;
}
.nm-flow-demo-step {
  flex: none;
  padding: 3px 7px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10px;
}
.nm-flow-stage-strip {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 4px;
}
.nm-flow-stage {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  color: var(--st-ink-3);
}
.nm-flow-stage-index {
  display: grid;
  flex: none;
  place-items: center;
  width: 19px;
  height: 19px;
  border: 1px solid var(--st-line);
  border-radius: 50%;
  background: var(--st-bg);
  font-size: 9px;
  font-weight: 650;
}
.nm-flow-stage.is-active { color: var(--st-brand-text); }
.nm-flow-stage.is-active .nm-flow-stage-index,
.nm-flow-stage.is-done .nm-flow-stage-index {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-flow-stage-label {
  min-width: 0;
  font-size: 9.5px;
  line-height: 1.25;
}
.nm-flow-track {
  position: relative;
  display: flex;
  align-items: center;
  height: 20px;
  margin: 0 18px;
}
.nm-flow-track-line {
  position: absolute;
  right: 0;
  left: 0;
  height: 2px;
  overflow: hidden;
  border-radius: 99px;
  background: var(--st-line);
}
.nm-flow-track-fill {
  display: block;
  width: 100%;
  height: 100%;
  transform: scaleX(var(--flow-scale, 0));
  transform-origin: left center;
  background: linear-gradient(90deg, var(--st-brand), var(--st-teal));
  transition: transform 520ms cubic-bezier(0.22, 1, 0.36, 1);
}
.nm-flow-packet {
  position: absolute;
  z-index: 1;
  top: 50%;
  left: var(--flow-position, 0%);
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  border: 1px solid var(--st-brand-line);
  border-radius: 50%;
  background: var(--st-bg);
  color: var(--st-brand-text);
  box-shadow: 0 0 0 4px color-mix(in srgb, var(--st-brand-soft) 60%, transparent);
  transform: translate(-50%, -50%);
  transition: left 520ms cubic-bezier(0.22, 1, 0.36, 1), color 180ms ease;
}
.nm-flow-track.is-return .nm-flow-packet { color: var(--st-teal); }
.nm-flow-track-caption {
  position: absolute;
  top: 50%;
  padding: 1px 5px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 9px;
  transform: translateY(-50%);
}
.nm-flow-track-caption--gateway { left: -18px; }
.nm-flow-track-caption--backend { right: -18px; }
.nm-flow-lanes {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 10px;
}
.nm-flow-lane {
  display: grid;
  align-content: start;
  gap: 8px;
  min-width: 0;
  padding: 10px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  transition: border-color 200ms ease, box-shadow 200ms ease, transform 200ms ease;
}
.nm-flow-lane.is-active {
  border-color: color-mix(in srgb, var(--flow-accent) 46%, var(--st-line));
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--st-brand-soft) 60%, transparent);
  transform: translateY(-1px);
}
.nm-flow-lane--gateway.is-active { --flow-accent: var(--st-brand); }
.nm-flow-lane--backend.is-active { --flow-accent: var(--st-teal); }
.nm-flow-lane-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.nm-flow-lane-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: 8px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.nm-flow-lane--backend .nm-flow-lane-icon { background: var(--st-bg-soft); color: var(--st-ink-2); }
.nm-flow-lane-title {
  min-width: 0;
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 650;
}
.nm-flow-lane-state {
  margin-left: auto;
  color: var(--st-ink-3);
  font-size: 9px;
  line-height: 1.3;
  text-align: right;
}
.nm-flow-code {
  display: grid;
  gap: 3px;
  min-width: 0;
  padding: 8px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg-soft);
}
.nm-flow-code-caption {
  margin: 0 0 2px;
  color: var(--st-ink-3);
  font-family: var(--st-font-sans);
  font-size: 9.5px;
}
.nm-flow-code code {
  display: block;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 9.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
  transition: color 220ms ease, opacity 220ms ease;
}
.nm-flow-code code.is-masked { color: var(--st-brand-text); }
.nm-flow-code code.is-restored { color: var(--st-teal); }
.nm-flow-backend-idle {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  min-height: 44px;
  color: var(--st-ink-3);
  font-family: var(--st-font-sans);
  font-size: 10px;
}
.nm-flow-safe-note {
  display: flex;
  align-items: flex-start;
  gap: 4px;
  color: var(--st-ink-3);
  font-family: var(--st-font-sans);
  font-size: 9.5px;
  line-height: 1.4;
}
.nm-flow-safe-note svg { flex: none; margin-top: 1px; }
.nm-flow-memory {
  display: flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink-3);
  font-size: 9.5px;
  line-height: 1.4;
}
.nm-flow-memory svg { flex: none; color: var(--st-teal); }
.nm-flow-current {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid color-mix(in srgb, var(--st-brand) 24%, var(--st-line));
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-brand-soft) 38%, var(--st-bg));
}
.nm-flow-current-dot {
  flex: none;
  width: 7px;
  height: 7px;
  margin-top: 5px;
  border-radius: 50%;
  background: var(--st-ink-3);
}
.nm-flow-current-dot.is-playing { background: var(--st-brand); box-shadow: 0 0 0 4px var(--st-brand-soft); }
.nm-flow-current-copy { display: grid; gap: 2px; min-width: 0; }
.nm-flow-current-copy strong { color: var(--st-ink); font-size: 10.5px; line-height: 1.4; }
.nm-flow-current-copy span { color: var(--st-ink-2); font-size: 10px; line-height: 1.45; }
.nm-flow-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 7px;
}
.nm-flow-controls-main { display: flex; flex-wrap: wrap; align-items: center; gap: 5px; }
.nm-flow-restart { margin-left: auto; }
@media (max-width: 639px) {
  .nm-flow-demo { gap: 10px; padding: 11px; }
  .nm-flow-stage-strip { grid-template-columns: 1fr; gap: 3px; }
  .nm-flow-stage { gap: 7px; }
  .nm-flow-stage-index { width: 20px; height: 20px; }
  .nm-flow-stage-label { font-size: 10.5px; }
  .nm-flow-track { margin: 0 14px; }
  .nm-flow-lanes { grid-template-columns: 1fr; gap: 8px; }
  .nm-flow-controls { align-items: stretch; }
  .nm-flow-controls-main { width: 100%; }
  .nm-flow-restart { margin-left: 0; }
}
@media (prefers-reduced-motion: reduce) {
  .nm-flow-track-fill, .nm-flow-packet, .nm-flow-lane { transition: none; }
}
</style>
