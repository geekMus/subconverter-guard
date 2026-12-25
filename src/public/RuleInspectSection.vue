<script setup lang="ts">
import { acceptLanguage, t } from "@shared/i18n";
import type { RuleInspectTarget, RuleInspection } from "@shared/types";
import RuleInspectWorkbench from "../web/components/rule-inspect/RuleInspectWorkbench.vue";

const props = withDefaults(
  defineProps<{
    preferredRemoteConfig?: string;
  }>(),
  { preferredRemoteConfig: "" },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Accept-Language": acceptLanguage(),
  };
  if (init?.body != null) headers["Content-Type"] = "application/json";
  const res = await fetch(path, { ...init, headers: { ...headers, ...(init?.headers ?? {}) } });
  if (!res.ok) {
    let message = t("请求失败（状态码 {status}）", { status: res.status });
    try {
      const data = (await res.json()) as { error?: string };
      if (data.error) message = data.error;
    } catch {
      // keep status fallback
    }
    throw new Error(message);
  }
  return (await res.json()) as T;
}

async function loadSources(): Promise<RuleInspectTarget[]> {
  const result = await request<{ targets?: RuleInspectTarget[] }>(
    "/api/public/rules/inspect/sources",
  );
  return Array.isArray(result.targets) ? result.targets : [];
}

function inspect(input: {
  ruleId?: string;
  url?: string;
  content?: string;
  name?: string;
}): Promise<RuleInspection> {
  return request<RuleInspection>("/api/public/rules/inspect", {
    method: "POST",
    body: JSON.stringify(input),
  });
}
</script>

<template>
  <div class="pub-inspect-section">
    <RuleInspectWorkbench
      :load-sources="loadSources"
      :inspect="inspect"
      :preferred-remote-config="props.preferredRemoteConfig"
      variant="public"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />
  </div>
</template>
