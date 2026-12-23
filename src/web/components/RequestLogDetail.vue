<script setup lang="ts">
import type { BlacklistType, RequestLogRecord } from "@shared/types";
import { Copy, Link2, ShieldBan } from "lucide-vue-next";
import { copyToClipboard } from "../clipboard";
import {
  ACTION_META,
  BLACKLIST_TYPE_META,
  formatBytes,
  formatExpireUnix,
  formatLatencyMs,
  requestUrlOf,
} from "../format";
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
    client_error: "客户端错误",
    http_5xx: "后端 5xx",
    rate_limited: "后端限流",
    timeout: "超时",
    connect_error: "连接失败",
    body_error: "响应读取失败",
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
  if (status === "hit") return { label: "缓存命中", className: "st-pill--ok" };
  if (status === "coalesced") return { label: "请求合并", className: "st-pill--accent" };
  if (status === "stale") return { label: "过期缓存兜底", className: "st-pill--warn" };
  return null;
}

async function copyText(text: string, label = "") {
  try {
    await copyToClipboard(text);
    emit("notify", label ? `已复制${label}` : "已复制到剪贴板", "ok");
  } catch {
    emit("notify", "复制失败，请手动复制", "err");
  }
}
</script>

<template>
  <div v-if="log" class="space-y-6 text-xs">
      <!-- Status row -->
      <div class="flex flex-wrap items-center gap-2">
        <el-tag class="st-pill st-pill--dot" :class="ACTION_META[log.action].className">
          {{ ACTION_META[log.action].label }}
          <span class="mono font-normal opacity-70">{{ log.statusCode }}</span>
        </el-tag>
        <el-tag class="st-pill">
          耗时 <span class="mono text-ink">{{ formatLatencyMs(log.latencyMs) }}</span>
        </el-tag>
        <el-tag class="st-pill">
          响应大小 <span class="mono text-ink">{{ formatBytes(log.responseBytes) }}</span>
        </el-tag>
        <el-tag v-if="log.backendName" class="st-pill">
          后端 <span class="text-ink">{{ log.backendName }}</span>
        </el-tag>
        <el-tag
          v-if="log.nodeCount != null"
          class="st-pill"
          title="订阅响应中可识别的节点数量；非订阅响应或旧日志为空"
        >
          订阅节点数 <span class="mono text-ink">{{ log.nodeCount }}</span>
        </el-tag>
        <el-tag
          v-if="log.shortCode"
          class="st-pill st-pill--accent"
          title="通过本站短链访问，详情里会显示对应的完整转换链接"
        >
          <Link2 class="h-3 w-3" />
          短链 <span class="mono">{{ log.shortCode }}</span>
        </el-tag>
        <el-tag
          v-if="log.cacheStatus && cacheMeta(log.cacheStatus)"
          class="st-pill"
          :class="cacheMeta(log.cacheStatus)!.className"
        >
          {{ cacheMeta(log.cacheStatus)!.label }}
        </el-tag>
        <el-tag
          v-if="log.responseKind === 'subscription'"
          class="st-pill st-pill--dot st-pill--ok"
          title="根据后端返回的状态码、响应头和内容识别为订阅配置"
        >
          订阅响应
        </el-tag>
        <el-tag
          v-else-if="log.responseKind === 'other'"
          class="st-pill st-pill--dot"
          title="后端返回了响应，但不包含订阅流量头或可识别的订阅配置内容"
        >
          非订阅响应
        </el-tag>
      </div>

      <!-- Attempt chain -->
      <section v-if="log.attempts && log.attempts.length > 0" class="space-y-2.5">
        <p class="st-rule-title">后端尝试记录（共 {{ log.attempts.length }} 次）</p>
        <div class="space-y-1.5">
          <div
            v-for="(attempt, idx) in log.attempts"
            :key="idx"
            class="flex flex-wrap items-center gap-2 rounded-field border border-line bg-soft px-3 py-2"
          >
            <span class="mono text-[11px] text-ink-3">#{{ idx + 1 }}</span>
            <span class="font-medium text-ink">{{ attempt.backendName }}</span>
            <el-tag class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
              {{ outcomeLabel(attempt.outcome) }}
            </el-tag>
            <span v-if="attempt.status" class="mono text-ink-2">{{ attempt.status }}</span>
            <span class="mono text-ink-3">{{ formatLatencyMs(attempt.latencyMs) }}</span>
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

      <!-- Matched rule -->
      <div
        v-if="log.matchedRuleValue"
        class="rounded-card border border-danger/25 bg-danger-soft p-4"
      >
        <div class="font-medium text-danger">命中黑名单规则 #{{ log.matchedRuleId }}</div>
        <div class="st-code-block mt-2 !border-transparent !bg-transparent !px-0 !py-0 text-ink">
          [{{ log.matchedRuleType ? (BLACKLIST_TYPE_META[log.matchedRuleType]?.label ?? log.matchedRuleType) : "规则" }}]
          {{ log.matchedRuleValue }}
        </div>
      </div>

      <!-- Request info -->
      <section class="space-y-2.5">
        <p class="st-rule-title">请求信息</p>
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
            <dt class="shrink-0 text-ink-3">请求方法</dt>
            <dd class="mono text-ink">{{ log.method }}</dd>
          </div>
          <div class="space-y-1.5">
            <dt class="text-ink-3">请求地址</dt>
            <dd class="flex items-start gap-2 rounded-field border border-line bg-surface px-2.5 py-2">
              <code class="mono min-w-0 flex-1 break-all text-[11px] leading-relaxed text-ink">{{ requestUrlOf(log) }}</code>
              <el-button
                class="st-el-icon-btn h-7 w-7 shrink-0"
                title="复制完整请求地址"
                aria-label="复制完整请求地址"
                @click="copyText(requestUrlOf(log), '请求地址')"
              >
                <Copy class="h-3.5 w-3.5" />
              </el-button>
            </dd>
          </div>
          <div v-if="log.shortCode" class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">短链路径</dt>
            <dd class="mono break-all text-ink">/d/{{ log.shortCode }}</dd>
          </div>
          <div v-if="log.shortCode || log.resolvedUrl" class="space-y-1.5">
            <dt class="text-ink-3">对应转换链接</dt>
            <dd v-if="log.resolvedUrl" class="flex items-start gap-2 rounded-field border border-line bg-surface px-2.5 py-2">
              <code class="mono min-w-0 flex-1 break-all text-[11px] leading-relaxed text-ink">{{ log.resolvedUrl }}</code>
              <el-button
                class="st-el-icon-btn h-7 w-7 shrink-0"
                title="复制对应转换链接"
                aria-label="复制对应转换链接"
                @click="copyText(log.resolvedUrl, '转换链接')"
              >
                <Copy class="h-3.5 w-3.5" />
              </el-button>
            </dd>
            <dd v-else class="text-ink-3">未记录</dd>
            <p class="text-[11px] leading-relaxed text-ink-3">
              通过 /d/&lt;code&gt; 访问时解析到的完整 /sub?... 链接，短链访问与普通请求共用防护、缓存和统计。
            </p>
          </div>
          <div class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">目标格式</dt>
            <dd class="mono text-ink">{{ log.target || "—" }}</dd>
          </div>
          <div class="flex items-start justify-between gap-4">
            <dt class="shrink-0 text-ink-3">User-Agent</dt>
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
              <el-button
                class="st-el-icon-btn h-7 w-7"
                title="复制订阅 ID"
                aria-label="复制订阅 ID"
                @click="copyText(id, '订阅 ID')"
              >
                <Copy class="h-3.5 w-3.5" />
              </el-button>
              <el-button
                class="st-el-icon-btn st-el-icon-btn--danger h-7 w-7"
                title="将该订阅 ID 加入黑名单"
                aria-label="将该订阅 ID 加入黑名单"
                @click="
                  emit('quickBan', { type: 'sub_id', pattern: id, reason: `来自日志 #${log.id}` })
                "
              >
                <ShieldBan class="h-3.5 w-3.5" />
              </el-button>
            </div>
          </div>
        </div>
        <p v-else-if="log.responseKind === 'other'" class="text-ink-3">
          未识别到订阅 ID（后端响应不是可识别的订阅配置）
        </p>
        <p v-else class="text-ink-3">未识别到订阅 ID</p>
      </section>

      <!-- Sub URLs -->
      <section class="space-y-2.5">
        <p class="st-rule-title">上游订阅地址（{{ log.subUrls.length }}）</p>
        <div v-if="log.subUrls.length > 0" class="space-y-2">
          <div
            v-for="u in log.subUrls"
            :key="u"
            class="rounded-field border border-line bg-soft p-3"
          >
            <div class="mono break-all text-ink">{{ u }}</div>
            <div class="mt-2.5 flex flex-wrap items-center gap-1">
              <UiButton @click="copyText(u, '订阅地址')" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                <Copy class="h-3 w-3" /> 复制地址
              </UiButton>
              <UiButton @click=" emit('quickBan', { type: 'url', pattern: u, reason: `来自日志 #${log.id}` }) " variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem] hover:text-danger">
                <ShieldBan class="h-3 w-3" /> 加入黑名单
              </UiButton>
            </div>
          </div>
        </div>
        <p v-else-if="log.responseKind === 'other'" class="text-ink-3">
          未识别到订阅地址（后端响应不是可识别的订阅配置）
        </p>
        <p v-else class="text-ink-3">未识别到订阅地址参数</p>
      </section>

      <!-- Domains -->
      <section v-if="log.subDomains.length > 0" class="space-y-2.5">
        <p class="st-rule-title">上游订阅域名</p>
        <div class="flex flex-wrap gap-1.5">
          <el-tag
            v-for="d in log.subDomains"
            :key="d"
            class="st-pill st-pill--action"
            title="点击将该域名加入黑名单"
            @click="
              emit('quickBan', { type: 'domain', pattern: d, reason: `来自日志 #${log.id}` })
            "
          >
            <span class="mono">{{ d }}</span>
            <ShieldBan class="h-3 w-3 opacity-70" />
          </el-tag>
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
            <div class="text-[11px] text-ink-3">上传</div>
            <div class="mono mt-0.5 text-ink">{{ formatBytes(log.userinfo.upload ?? 0) }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">下载</div>
            <div class="mono mt-0.5 text-ink">{{ formatBytes(log.userinfo.download ?? 0) }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">总量</div>
            <div class="mono mt-0.5 text-ink">{{ formatBytes(log.userinfo.total ?? 0) }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">到期</div>
            <div class="mono mt-0.5 text-ink">{{ formatExpireUnix(log.userinfo.expire) }}</div>
          </div>
        </div>
      </section>

      <!-- Error -->
      <section v-if="log.errorMessage" class="space-y-2.5">
        <p class="st-rule-title">错误详情</p>
        <pre
          class="mono rounded-field bg-danger-soft p-3 text-[11px] leading-relaxed break-all whitespace-pre-wrap text-danger"
        >{{ log.errorMessage }}</pre>
      </section>
  </div>
</template>
