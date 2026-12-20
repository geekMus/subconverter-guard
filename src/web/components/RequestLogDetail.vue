<script setup lang="ts">
import type { BlacklistType, RequestLogRecord } from "@shared/types";
import { Copy, ShieldBan } from "lucide-vue-next";
import { copyToClipboard } from "../clipboard";
import { ACTION_META, BLACKLIST_TYPE_META, formatBytes, formatExpireUnix } from "../format";
import { ipGeoText } from "../ipGeo";
import UiButton from "./ui/UiButton.vue";

defineProps<{
  log: RequestLogRecord;
}>();

const emit = defineEmits<{
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

function outcomeLabel(outcome: string): string {
  const map: Record<string, string> = {
    success: "成功",
    client_error: "请求有误",
    http_5xx: "后端异常",
    rate_limited: "后端请求过多",
    timeout: "超时",
    connect_error: "连接失败",
    body_error: "返回内容读取失败",
    adapter_error: "适配器错误",
  };
  return map[outcome] ?? outcome;
}

function outcomeTone(outcome: string): string {
  if (outcome === "success") return "st-pill--ok";
  if (outcome === "client_error") return "";
  if (outcome === "rate_limited") return "st-pill--warn";
  return "st-pill--danger";
}

function cacheMeta(status: string | null): { label: string; className: string } | null {
  if (status === "hit") return { label: "使用缓存", className: "st-pill--ok" };
  if (status === "coalesced") return { label: "同时请求合并", className: "st-pill--accent" };
  if (status === "stale") return { label: "使用过期缓存", className: "st-pill--warn" };
  return null;
}

async function copyText(text: string) {
  try {
    await copyToClipboard(text);
    emit("notify", "已复制到剪贴板", "ok");
  } catch {
    emit("notify", "复制失败，请手动选中复制", "err");
  }
}
</script>

<template>
  <div v-if="log" class="space-y-6 text-xs">
      <!-- Status row -->
      <div class="flex flex-wrap items-center gap-2">
        <span class="st-pill st-pill--dot" :class="ACTION_META[log.action].className">
          {{ ACTION_META[log.action].label }}
          <span class="mono font-normal opacity-70">{{ log.statusCode }}</span>
        </span>
        <span class="st-pill">
          耗时 <span class="mono text-ink">{{ log.latencyMs }} ms</span>
        </span>
        <span class="st-pill">
          返回大小 <span class="mono text-ink">{{ formatBytes(log.responseBytes) }}</span>
        </span>
        <span v-if="log.backendName" class="st-pill">
          后端 <span class="text-ink">{{ log.backendName }}</span>
        </span>
        <span v-if="log.nodeCount != null" class="st-pill" title="仅统计可识别订阅格式；旧日志或未知格式为空">
          节点 <span class="mono text-ink">{{ log.nodeCount }}</span>
        </span>
        <span
          v-if="log.cacheStatus && cacheMeta(log.cacheStatus)"
          class="st-pill"
          :class="cacheMeta(log.cacheStatus)!.className"
        >
          {{ cacheMeta(log.cacheStatus)!.label }}
        </span>
        <span
          v-if="log.responseKind === 'subscription'"
          class="st-pill st-pill--dot st-pill--ok"
          title="根据后端返回的状态码、响应头和内容识别为订阅配置"
        >
          订阅响应
        </span>
        <span
          v-else-if="log.responseKind === 'other'"
          class="st-pill st-pill--dot"
          title="后端返回了响应，但不包含订阅流量头或可识别的订阅配置内容"
        >
          非订阅响应
        </span>
      </div>

      <!-- Attempt chain -->
      <section v-if="log.attempts && log.attempts.length > 0" class="space-y-2.5">
        <p class="st-rule-title">尝试过程（共 {{ log.attempts.length }} 次）</p>
        <div class="space-y-1.5">
          <div
            v-for="(attempt, idx) in log.attempts"
            :key="idx"
            class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-soft px-3 py-2"
          >
            <span class="mono text-[10px] text-ink-3">#{{ idx + 1 }}</span>
            <span class="font-medium text-ink">{{ attempt.backendName }}</span>
            <span class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
              {{ outcomeLabel(attempt.outcome) }}
            </span>
            <span v-if="attempt.status" class="mono text-ink-2">{{ attempt.status }}</span>
            <span class="mono text-ink-3">{{ attempt.latencyMs }} ms</span>
            <span
              v-if="attempt.error"
              class="min-w-0 flex-1 truncate text-[11px] text-danger"
              :title="attempt.error"
            >
              {{ attempt.error }}
            </span>
          </div>
        </div>
      </section>

      <!-- Route decision -->
      <section v-if="log.routeRule || log.routeReason" class="space-y-2.5">
        <p class="st-rule-title">路由决策解释</p>
        <dl class="space-y-2.5 rounded-card border border-line bg-soft p-4">
          <div v-if="log.routeRule" class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">命中能力路由规则</dt>
            <dd class="text-right font-medium text-ink">{{ log.routeRule }}</dd>
          </div>
          <div v-if="log.routeReason" class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">选择 / 过滤原因</dt>
            <dd class="mono min-w-0 text-right break-all text-ink-2">{{ log.routeReason }}</dd>
          </div>
        </dl>
      </section>

      <!-- Matched rule -->
      <div
        v-if="log.matchedRuleValue"
        class="rounded-card border border-danger/25 bg-danger-soft p-4"
      >
        <div class="font-medium text-danger">被黑名单规则 #{{ log.matchedRuleId }} 拦截</div>
        <div class="st-code-block mt-2 !border-transparent !bg-transparent !px-0 !py-0 text-ink">
          [{{ log.matchedRuleType ? (BLACKLIST_TYPE_META[log.matchedRuleType]?.label ?? log.matchedRuleType) : "规则" }}]
          {{ log.matchedRuleValue }}
        </div>
      </div>

      <!-- Basic info -->
      <section class="space-y-2.5">
        <p class="st-rule-title">基本信息</p>
        <dl class="space-y-2.5 rounded-card border border-line bg-soft p-4">
          <div class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">客户端 IP</dt>
            <dd class="min-w-0 text-right">
              <div class="mono break-all text-ink">{{ log.clientIp }}</div>
              <div v-if="ipGeoText(log.clientIp)" class="mt-0.5 break-all text-[11px] text-ink-3">
                {{ ipGeoText(log.clientIp) }}
              </div>
            </dd>
          </div>
          <div class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">请求路径</dt>
            <dd class="mono min-w-0 text-right break-all text-ink">
              {{ log.method }} {{ log.path }}
            </dd>
          </div>
          <div class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">转换格式</dt>
            <dd class="mono text-ink">{{ log.target || "—" }}</dd>
          </div>
          <div
            v-if="log.queryRaw && log.responseKind !== 'subscription'"
            class="flex items-start justify-between gap-4"
          >
            <dt class="shrink-0 text-ink-3">请求查询</dt>
            <dd class="mono min-w-0 text-right break-all text-ink-2">
              {{ log.queryRaw }}
            </dd>
          </div>
          <div class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">客户端标识（User-Agent）</dt>
            <dd class="mono min-w-0 text-right break-all text-ink">
              {{ log.userAgent || "—" }}
            </dd>
          </div>
        </dl>
      </section>

      <!-- Sub IDs -->
      <section class="space-y-2.5">
        <p class="st-rule-title">订阅 ID（{{ log.subIds.length }}）</p>
        <div v-if="log.subIds.length > 0" class="space-y-1.5">
          <div
            v-for="id in log.subIds"
            :key="id"
            class="flex items-center justify-between gap-2 rounded-field border border-line bg-soft px-3 py-2"
          >
            <span class="mono min-w-0 break-all text-ink">{{ id }}</span>
            <div class="flex shrink-0 items-center gap-0.5">
              <button
                type="button"
                class="st-icon-btn h-7 w-7"
                title="复制"
                aria-label="复制订阅 ID"
                @click="copyText(id)"
              >
                <Copy class="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                class="st-icon-btn st-icon-btn--danger h-7 w-7"
                title="拉黑该订阅 ID"
                aria-label="拉黑该订阅 ID"
                @click="
                  emit('quickBan', { type: 'sub_id', pattern: id, reason: `来自日志 #${log.id}` })
                "
              >
                <ShieldBan class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
        <p v-else-if="log.responseKind === 'other'" class="text-ink-3">
          没有识别到订阅 ID（后端返回未识别为订阅配置）
        </p>
        <p v-else class="text-ink-3">没有识别到订阅 ID</p>
      </section>

      <!-- Sub URLs -->
      <section class="space-y-2.5">
        <p class="st-rule-title">订阅地址（{{ log.subUrls.length }}）</p>
        <div v-if="log.subUrls.length > 0" class="space-y-2">
          <div
            v-for="u in log.subUrls"
            :key="u"
            class="rounded-field border border-line bg-soft p-3"
          >
            <div class="mono break-all text-ink">{{ u }}</div>
            <div class="mt-2.5 flex flex-wrap items-center gap-1">
              <UiButton @click="copyText(u)" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                <Copy class="h-3 w-3" /> 复制地址
              </UiButton>
              <UiButton @click=" emit('quickBan', { type: 'url', pattern: u, reason: `来自日志 #${log.id}` }) " variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem] hover:text-danger">
                <ShieldBan class="h-3 w-3" /> 拉黑该地址
              </UiButton>
            </div>
          </div>
        </div>
        <p v-else-if="log.responseKind === 'other'" class="text-ink-3">
          未记录订阅地址（后端返回未识别为订阅配置）
        </p>
        <p v-else class="text-ink-3">没有订阅地址参数</p>
      </section>

      <!-- Domains -->
      <section v-if="log.subDomains.length > 0" class="space-y-2.5">
        <p class="st-rule-title">订阅域名</p>
        <div class="flex flex-wrap gap-1.5">
          <button
            v-for="d in log.subDomains"
            :key="d"
            type="button"
            class="st-pill transition-colors hover:border-danger/35 hover:text-danger"
            title="点击拉黑该域名"
            @click="
              emit('quickBan', { type: 'domain', pattern: d, reason: `来自日志 #${log.id}` })
            "
          >
            <span class="mono">{{ d }}</span>
            <ShieldBan class="h-3 w-3 opacity-70" />
          </button>
        </div>
      </section>

      <!-- Remote config -->
      <section v-if="log.configUrl" class="space-y-2.5">
        <p class="st-rule-title">远程配置地址</p>
        <div class="st-code-block bg-soft">{{ log.configUrl }}</div>
      </section>

      <!-- Subscription userinfo -->
      <section v-if="log.userinfo" class="space-y-2.5">
        <p class="st-rule-title">订阅流量信息</p>
        <div class="grid grid-cols-2 gap-3 rounded-card border border-line bg-soft p-4">
          <div>
            <div class="text-[10.5px] text-ink-3">上传</div>
            <div class="mono mt-0.5 text-ink">{{ formatBytes(log.userinfo.upload ?? 0) }}</div>
          </div>
          <div>
            <div class="text-[10.5px] text-ink-3">下载</div>
            <div class="mono mt-0.5 text-ink">{{ formatBytes(log.userinfo.download ?? 0) }}</div>
          </div>
          <div>
            <div class="text-[10.5px] text-ink-3">总量</div>
            <div class="mono mt-0.5 text-ink">{{ formatBytes(log.userinfo.total ?? 0) }}</div>
          </div>
          <div>
            <div class="text-[10.5px] text-ink-3">到期</div>
            <div class="mono mt-0.5 text-ink">{{ formatExpireUnix(log.userinfo.expire) }}</div>
          </div>
        </div>
      </section>

      <!-- Error -->
      <section v-if="log.errorMessage" class="space-y-2.5">
        <p class="st-rule-title">响应 / 错误摘要</p>
        <pre
          class="mono rounded-field bg-danger-soft p-3 text-[11px] leading-relaxed break-all whitespace-pre-wrap text-danger"
        >{{ log.errorMessage }}</pre>
      </section>
  </div>
</template>
