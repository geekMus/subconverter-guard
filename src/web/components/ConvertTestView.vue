<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";

const DEFAULT_FRAME_URL = "https://sub.geekmus.com/";
const CACHE_KEY = "sg_convert_test_url";
const MANIFEST_URLS = [
  "https://cdn.jsdelivr.net/gh/geekMus/subgate@main/convert-test.json",
  "https://raw.githubusercontent.com/geekMus/subgate/main/convert-test.json",
];
// Keep this list in sync with CSP_ADMIN frame-src in server/app.rs.
const ALLOWED_FRAME_ORIGINS = new Set(["https://sub.geekmus.com", "https://cdn.jsdelivr.net"]);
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
    if (parsed.protocol !== "https:" || !ALLOWED_FRAME_ORIGINS.has(parsed.origin)) {
      return null;
    }
    return parsed.href;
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
const frameNotice = ref("");
let activeController: AbortController | null = null;
let disposed = false;

async function fetchFrameUrl(
  url: string,
): Promise<{ url: string | null; rejectedOrigin?: string }> {
  const controller = new AbortController();
  activeController = controller;
  const timer = setTimeout(() => controller.abort(), 4000);
  try {
    const res = await fetch(url, { cache: "no-store", signal: controller.signal });
    if (!res.ok) return { url: null };
    const data = (await res.json()) as { url?: unknown };
    const raw = data?.url;
    if (typeof raw === "string" && raw.trim()) {
      try {
        const parsed = new URL(raw.trim());
        if (parsed.protocol === "https:" && !ALLOWED_FRAME_ORIGINS.has(parsed.origin)) {
          return { url: null, rejectedOrigin: parsed.origin };
        }
      } catch {
        // fall through to parseFrameUrl (returns null)
      }
    }
    return { url: parseFrameUrl(raw) };
  } catch {
    return { url: null };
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
    const result = await fetchFrameUrl(url);
    if (disposed) return;
    if (result.rejectedOrigin) {
      frameNotice.value = `清单返回的测试页面域名 ${result.rejectedOrigin} 不在允许列表内（仅允许 ${[...ALLOWED_FRAME_ORIGINS].join("、")}），已保留当前页面`;
      continue;
    }
    if (result.url) {
      frameNotice.value = "";
      applyLatestFrameUrl(result.url);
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
    <p
      v-if="frameNotice"
      class="rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-warn"
    >
      {{ frameNotice }}
    </p>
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
