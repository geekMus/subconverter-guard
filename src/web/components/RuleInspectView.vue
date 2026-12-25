<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleInspectTarget, RuleInspection } from "@shared/types";
import { ArrowLeft } from "lucide-vue-next";
import { api } from "../api";
import type { RuleForkPayload } from "./rule-manager/ruleStudio";
import UiButton from "./ui/UiButton.vue";
import RuleInspectWorkbench from "./rule-inspect/RuleInspectWorkbench.vue";

withDefaults(
  defineProps<{
    focusRuleId?: string;
  }>(),
  { focusRuleId: "" },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  openRules: [];
  forkRule: [payload: RuleForkPayload];
  focusConsumed: [];
}>();

async function loadSources(): Promise<RuleInspectTarget[]> {
  const result = await api.inspectRuleSources();
  return Array.isArray(result.targets) ? result.targets : [];
}

function inspect(input: {
  ruleId?: string;
  url?: string;
  content?: string;
  name?: string;
}): Promise<RuleInspection> {
  return api.inspectRule(input);
}
</script>

<template>
  <div class="st-page st-inspect-page">
    <RuleInspectWorkbench
      :load-sources="loadSources"
      :inspect="inspect"
      :focus-rule-id="focusRuleId"
      variant="admin"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @open-rules="emit('openRules')"
      @fork-rule="(payload) => emit('forkRule', payload)"
      @focus-consumed="emit('focusConsumed')"
    >
      <template #actions>
        <UiButton type="button" variant="quiet" size="sm" @click="emit('openRules')">
          <ArrowLeft class="h-3.5 w-3.5" />
          {{ t("前往规则管理") }}
        </UiButton>
      </template>
    </RuleInspectWorkbench>
  </div>
</template>

<style scoped>
.st-inspect-page {
  gap: 12px;
}
</style>
