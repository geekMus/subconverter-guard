<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";

const DEFAULT_FRAME_URL = "https://sub.geekmus.com/";
const CACHE_KEY = "sg_convert_test_url";
const MANIFEST_URLS = [
  "https://cdn.jsdelivr.net/gh/geekMus/subgate@main/convert-test.json",
  "https://raw.githubusercontent.com/geekMus/subgate/main/convert-test.json",
];
const emit = defineEmits<{
  prompt: [payload: { message: string; actionLabel: string; duration?: number; onAction: () => void }];
  dismissPrompt: [];
}>();

function parseFrameUrl(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const value = raw.trim();
  if (!value) return null;
  try {
    const parsed = new URL(value);
    return parsed.protocol === "https:" ? parsed.href : null;
  } catch {
    return null;
  }
}

function readCachedFrameUrl(): string | null {
  try {
    return parseFrameUrl(localStorage.getItem(CACHE_KEY));
  } catch {
    return null;
  }
}

function writeCachedFrameUrl(url: string) {
  try {
    localStorage.setItem(CACHE_KEY, url);
  } catch {
    // localStorage 不可用时仍保持本次页面可用
  }
}

const cachedFrameUrl = readCachedFrameUrl();
const frameUrl = ref(cachedFrameUrl ?? DEFAULT_FRAME_URL);
let activeController: AbortController | null = null;
let disposed = false;

async function fetchFrameUrl(url: string): Promise<string | null> {
  const controller = new AbortController();
  activeController = controller;
  const timer = setTimeout(() => controller.abort(), 4000);
  try {
    const res = await fetch(url, { cache: "no-store", signal: controller.signal });
    if (!res.ok) return null;
    const data = (await res.json()) as { url?: unknown };
    return parseFrameUrl(data?.url);
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
    if (activeController === controller) activeController = null;
  }
}

function applyLatestFrameUrl(latest: string) {
  const previous = frameUrl.value;
  writeCachedFrameUrl(latest);
  if (latest === previous) return;
  if (cachedFrameUrl === null) {
    // 首次获取没有旧地址可保留，直接使用最新地址并写入缓存
    frameUrl.value = latest;
    return;
  }
  emit("prompt", {
    message: "转换测试页面地址有更新",
    actionLabel: "切换",
    duration: 8000,
    onAction: () => {
      if (disposed) return;
      frameUrl.value = latest;
    },
  });
}

async function loadFrameUrl() {
  for (const url of MANIFEST_URLS) {
    if (disposed) return;
    const next = await fetchFrameUrl(url);
    if (disposed) return;
    if (next) {
      applyLatestFrameUrl(next);
      return;
    }
  }
}

onMounted(() => {
  void loadFrameUrl();
});

onBeforeUnmount(() => {
  disposed = true;
  activeController?.abort();
  emit("dismissPrompt");
});
</script>

<template>
  <div class="st-page st-page--fill">
    <section class="st-card st-convert-embed-card">
      <iframe
        class="st-convert-frame"
        :src="frameUrl"
        title="转换测试"
        loading="eager"
        referrerpolicy="no-referrer"
        allow="clipboard-read; clipboard-write"
      />
    </section>
  </div>
</template>
