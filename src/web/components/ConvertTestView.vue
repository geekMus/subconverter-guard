<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";

const DEFAULT_FRAME_URL = "https://sub.geekmus.com/";
const MANIFEST_URLS = [
  "https://cdn.jsdelivr.net/gh/geekMus/subgate@main/convert-test.json",
  "https://raw.githubusercontent.com/geekMus/subgate/main/convert-test.json",
];
const frameUrl = ref(DEFAULT_FRAME_URL);
let activeController: AbortController | null = null;
let disposed = false;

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

async function loadFrameUrl() {
  for (const url of MANIFEST_URLS) {
    if (disposed) return;
    const next = await fetchFrameUrl(url);
    if (disposed) return;
    if (next) {
      frameUrl.value = next;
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
