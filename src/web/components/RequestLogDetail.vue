<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BlacklistType, RequestLogRecord } from "@shared/types";
import {
  ArrowDown,
  ArrowUp,
  CalendarClock,
  Check,
  CircleAlert,
  Copy,
  Database,
  FileText,
  Gauge,
  Globe,
  Hash,
  Layers,
  Link2,
  Lock,
  Server,
  Settings2,
  ShieldBan,
  Timer,
} from "lucide-vue-next";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { isMaskedUrl, useStarStatus } from "../composables/useStarStatus";
import {
  ACTION_META,
  BLACKLIST_TYPE_META,
  formatBytes,
  formatExpireUnix,
  formatLatencyMs,
  requestUrlOf,
  sanitizeConfigUrl,
  sanitizeLogUrl,
} from "../format";
import { ipGeoText } from "../ipGeo";

defineProps<{
  log: RequestLogRecord;
}>();

const emit = defineEmits<{
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const { unlockSubscriptionUrls } = useStarStatus();

function unlockMasked() {
  void unlockSubscriptionUrls((msg, tone) => emit("notify", msg, tone));
}

function subIdCopyKey(id: string): string {
  return `sub-id:${id}`;
}

function subUrlCopyKey(url: string): string {
  return `sub-url:${url}`;
}

function outcomeLabel(outcome: string): string {
  const map: Record<string, string> = {
    success: t("成功"),
    client_error: t("客户端错误"),
    http_5xx: t("后端 5xx"),
    rate_limited: t("后端限流"),
    timeout: t("超时"),
    connect_error: t("连接失败"),
    body_error: t("响应读取失败"),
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
  if (status === "hit") return { label: t("缓存命中"), className: "st-pill--ok" };
  if (status === "coalesced") return { label: t("请求合并"), className: "st-pill--accent" };
  if (status === "stale") return { label: t("过期缓存兜底"), className: "st-pill--warn" };
  return null;
}

async function copyText(text: string, label = "", key = "") {
  try {
    await copyToClipboard(text);
    if (key) markCopied(key);
    emit("notify", label ? t("已复制{label}", { label }) : t("已复制到剪贴板"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}
</script>

<template>
  <div v-if="log" class="log-detail">
    <section class="log-summary" :aria-label="t('请求结果概览')">
      <div class="log-summary-tags">
        <el-tag class="st-pill st-pill--dot" :class="ACTION_META[log.action].className">
          {{ ACTION_META[log.action].label }}
          <span class="mono log-status-code">{{ log.statusCode }}</span>
        </el-tag>
        <el-tag
          v-if="log.responseKind === 'subscription'"
          class="st-pill st-pill--dot st-pill--ok"
          :title="t('根据后端返回的状态码、响应头和内容识别为订阅配置')"
        >
          {{ t("订阅响应") }}
        </el-tag>
        <el-tag
          v-else-if="log.responseKind === 'other'"
          class="st-pill st-pill--dot"
          :title="t('后端返回了响应，但不包含订阅流量头或可识别的订阅配置内容')"
        >
          {{ t("非订阅响应") }}
        </el-tag>
        <el-tag
          v-if="log.cacheStatus && cacheMeta(log.cacheStatus)"
          class="st-pill"
          :class="cacheMeta(log.cacheStatus)!.className"
        >
          {{ cacheMeta(log.cacheStatus)!.label }}
        </el-tag>
        <el-tag
          v-if="log.shortCode"
          class="st-pill st-pill--accent"
          :title="t('通过本站短链访问')"
        >
          <Link2 class="h-3 w-3" />
          {{ t("短链") }} <span class="mono">{{ log.shortCode }}</span>
        </el-tag>
      </div>
      <div class="log-stat-grid">
        <div class="log-stat-cell log-tone--blue">
          <span class="log-stat-icon"><Timer class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("耗时") }}</span>
            <span class="log-stat-value mono">{{ formatLatencyMs(log.latencyMs) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--teal">
          <span class="log-stat-icon"><FileText class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("响应大小") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.responseBytes) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--violet">
          <span class="log-stat-icon"><Server class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("后端") }}</span>
            <span class="log-stat-value" :title="log.backendName || undefined">{{ log.backendName || "—" }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--amber">
          <span class="log-stat-icon"><Layers class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label" :title="t('订阅响应中可识别的节点数量；非订阅响应或旧日志为空')">{{ t("订阅节点") }}</span>
            <span class="log-stat-value mono">{{ log.nodeCount != null ? log.nodeCount : "—" }}</span>
          </div>
        </div>
      </div>
    </section>

    <section v-if="log.matchedRuleValue" class="log-matched" role="note">
      <span class="log-matched-icon"><ShieldBan class="h-4 w-4" /></span>
      <div class="log-matched-copy">
        <p class="log-matched-title">{{ t("命中黑名单规则") }} <span class="mono">#{{ log.matchedRuleId }}</span></p>
        <p class="log-matched-rule">
          <span class="log-rule-type">
            [{{ log.matchedRuleType ? (BLACKLIST_TYPE_META[log.matchedRuleType]?.label ?? log.matchedRuleType) : t("规则") }}]
          </span>
          <span>{{ log.matchedRuleValue }}</span>
        </p>
      </div>
    </section>

    <section v-if="log.attempts && log.attempts.length > 0" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--blue"><Server class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("后端尝试") }}</h3>
        <span class="log-count">{{ t("{count} 次", { count: log.attempts.length }) }}</span>
      </header>
      <div class="log-card">
        <div v-for="(attempt, idx) in log.attempts" :key="idx" class="log-attempt-row">
          <span class="log-attempt-index mono">#{{ idx + 1 }}</span>
          <span class="log-attempt-name">{{ attempt.backendName }}</span>
          <el-tag class="st-pill st-pill--dot" :class="outcomeTone(attempt.outcome)">
            {{ outcomeLabel(attempt.outcome) }}
          </el-tag>
          <span class="log-attempt-metrics mono">
            <span v-if="attempt.status">{{ attempt.status }}</span>
            <span>{{ formatLatencyMs(attempt.latencyMs) }}</span>
          </span>
          <span v-if="attempt.error" class="log-attempt-error" :title="attempt.error">
            {{ attempt.error }}
          </span>
        </div>
      </div>
    </section>

    <section class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--teal"><FileText class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("请求信息") }}</h3>
      </header>
      <div class="log-card log-request-card">
        <div class="log-field-block">
          <span class="log-field-label">{{ t("请求地址") }}</span>
          <div class="log-code-box log-code-box--primary log-code-box--action">
            <code class="log-url-code">{{ requestUrlOf(log) }}</code>
            <button
              v-if="!isMaskedUrl(requestUrlOf(log))"
              type="button"
              class="log-copy-btn"
              :class="{ 'is-copied': isCopied('request-url') }"
              :title="isCopied('request-url') ? t('已复制请求地址') : t('复制完整请求地址')"
              :aria-label="isCopied('request-url') ? t('已复制请求地址') : t('复制完整请求地址')"
              @click="copyText(requestUrlOf(log), t('请求地址'), 'request-url')"
            >
              <Check v-if="isCopied('request-url')" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("request-url") ? t("已复制") : t("复制") }}
            </button>
            <button
              v-else
              type="button"
              class="log-copy-btn"
              :title="t('解锁')"
              :aria-label="t('解锁')"
              @click="unlockMasked"
            >
              <Lock class="h-3.5 w-3.5" />
              {{ t("解锁") }}
            </button>
          </div>
        </div>

        <div v-if="log.shortCode || (log.resolvedUrl && sanitizeLogUrl(log.resolvedUrl))" class="log-field-block">
          <span class="log-field-label">{{ t("对应转换链接") }}</span>
          <div v-if="log.resolvedUrl && sanitizeLogUrl(log.resolvedUrl)" class="log-code-box log-code-box--action">
            <code class="log-url-code">{{ sanitizeLogUrl(log.resolvedUrl) }}</code>
            <button
              v-if="!isMaskedUrl(sanitizeLogUrl(log.resolvedUrl))"
              type="button"
              class="log-copy-btn"
              :class="{ 'is-copied': isCopied('resolved-url') }"
              :title="isCopied('resolved-url') ? t('已复制转换链接') : t('复制对应转换链接')"
              :aria-label="isCopied('resolved-url') ? t('已复制转换链接') : t('复制对应转换链接')"
              @click="copyText(sanitizeLogUrl(log.resolvedUrl), t('转换链接'), 'resolved-url')"
            >
              <Check v-if="isCopied('resolved-url')" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("resolved-url") ? t("已复制") : t("复制") }}
            </button>
            <button
              v-else
              type="button"
              class="log-copy-btn"
              :title="t('解锁')"
              :aria-label="t('解锁')"
              @click="unlockMasked"
            >
              <Lock class="h-3.5 w-3.5" />
              {{ t("解锁") }}
            </button>
          </div>
          <p v-else class="log-inline-empty">{{ t("未记录") }}</p>
          <p class="log-field-hint">{{ t("通过短链访问时对应的完整转换链接。") }}</p>
        </div>

        <dl class="log-info-grid">
          <div v-if="log.shortCode" class="log-info-item">
            <dt>{{ t("短链路径") }}</dt>
            <dd class="mono">/d/{{ log.shortCode }}</dd>
          </div>
          <div class="log-info-item">
            <dt>{{ t("客户端 IP") }}</dt>
            <dd>
              <span class="mono">{{ log.clientIp }}</span>
              <span v-if="ipGeoText(log.clientIp)" class="log-geo">{{ ipGeoText(log.clientIp) }}</span>
            </dd>
          </div>
          <div class="log-info-item">
            <dt>{{ t("请求方法") }}</dt>
            <dd class="mono">{{ log.method }}</dd>
          </div>
          <div class="log-info-item">
            <dt>{{ t("目标格式") }}</dt>
            <dd class="mono">{{ log.target || "—" }}</dd>
          </div>
          <div class="log-info-item log-info-item--wide">
            <dt>User-Agent</dt>
            <dd class="mono">{{ log.userAgent || "—" }}</dd>
          </div>
        </dl>
      </div>
    </section>

    <section class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--violet"><Hash class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("订阅 ID") }}</h3>
        <span class="log-count">{{ log.subIds.length }}</span>
      </header>
      <div v-if="log.subIds.length > 0" class="log-card">
        <div v-for="id in log.subIds" :key="id" class="log-list-row">
          <span class="log-list-main mono">{{ id }}</span>
          <div class="log-row-actions">
            <button
              v-if="!isMaskedUrl(id)"
              type="button"
              class="log-text-btn"
              :class="{ 'is-copied': isCopied(subIdCopyKey(id)) }"
              :title="isCopied(subIdCopyKey(id)) ? t('已复制订阅 ID') : t('复制订阅 ID')"
              :aria-label="isCopied(subIdCopyKey(id)) ? t('已复制订阅 ID') : t('复制订阅 ID')"
              @click="copyText(id, t('订阅 ID'), subIdCopyKey(id))"
            >
              <Check v-if="isCopied(subIdCopyKey(id))" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied(subIdCopyKey(id)) ? t("已复制") : t("复制") }}
            </button>
            <button
              v-if="!isMaskedUrl(id)"
              type="button"
              class="log-text-btn log-text-btn--danger"
              :title="t('将该订阅 ID 加入黑名单')"
              :aria-label="t('将该订阅 ID 加入黑名单')"
              @click="emit('quickBan', { type: 'sub_id', pattern: id, reason: t('来自日志 #{id}', { id: log.id }) })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              <span>{{ t("拉黑") }}</span>
            </button>
            <button
              v-else
              type="button"
              class="log-text-btn"
              :title="t('解锁')"
              :aria-label="t('解锁')"
              @click="unlockMasked"
            >
              <Lock class="h-3.5 w-3.5" />
              <span>{{ t("解锁") }}</span>
            </button>
          </div>
        </div>
      </div>
      <p v-else class="log-empty-card">
        {{ log.responseKind === "other" ? t("未识别到订阅 ID（后端响应不是可识别的订阅配置）") : t("未识别到订阅 ID") }}
      </p>
    </section>

    <section class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--cyan"><Link2 class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("上游订阅链接") }}</h3>
        <span class="log-count">{{ log.subUrls.length }}</span>
      </header>
      <div v-if="log.subUrls.length > 0" class="log-card">
        <div v-for="u in log.subUrls" :key="u" class="log-url-row">
          <code class="log-url-code">{{ u }}</code>
          <div class="log-row-actions">
            <button
              v-if="!isMaskedUrl(u)"
              type="button"
              class="log-text-btn"
              :class="{ 'is-copied': isCopied(subUrlCopyKey(u)) }"
              :title="isCopied(subUrlCopyKey(u)) ? t('已复制订阅链接') : t('复制订阅链接')"
              :aria-label="isCopied(subUrlCopyKey(u)) ? t('已复制订阅链接') : t('复制订阅链接')"
              @click="copyText(u, t('订阅链接'), subUrlCopyKey(u))"
            >
              <Check v-if="isCopied(subUrlCopyKey(u))" class="h-3.5 w-3.5" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied(subUrlCopyKey(u)) ? t("已复制") : t("复制") }}
            </button>
            <button
              v-if="!isMaskedUrl(u)"
              type="button"
              class="log-text-btn log-text-btn--danger"
              :title="t('将该订阅链接加入黑名单')"
              @click="emit('quickBan', { type: 'url', pattern: u, reason: t('来自日志 #{id}', { id: log.id }) })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              {{ t("加入黑名单") }}
            </button>
            <button
              v-else
              type="button"
              class="log-text-btn"
              :title="t('解锁')"
              @click="unlockMasked"
            >
              <Lock class="h-3.5 w-3.5" />
              {{ t("解锁") }}
            </button>
          </div>
        </div>
      </div>
      <p v-else class="log-empty-card">
        {{ log.responseKind === "other" ? t("未识别到订阅链接（后端响应不是可识别的订阅配置）") : t("未识别到订阅链接参数") }}
      </p>
    </section>

    <section v-if="log.subDomains.length > 0" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--amber"><Globe class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("上游订阅域名") }}</h3>
        <span class="log-count">{{ log.subDomains.length }}</span>
        <span class="log-section-hint">{{ t("点击域名加入黑名单") }}</span>
      </header>
      <div class="log-domain-list">
        <button
          v-for="d in log.subDomains"
          :key="d"
          type="button"
          class="log-domain-chip"
          :title="t('点击将该域名加入黑名单')"
          @click="emit('quickBan', { type: 'domain', pattern: d, reason: t('来自日志 #{id}', { id: log.id }) })"
        >
          <span class="mono">{{ d }}</span>
          <ShieldBan class="h-3 w-3" />
        </button>
      </div>
    </section>

    <section v-if="sanitizeConfigUrl(log.configUrl)" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--blue"><Settings2 class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("规则地址") }}</h3>
      </header>
      <div class="log-card log-code-card log-code-box--action">
        <code class="log-url-code">{{ sanitizeConfigUrl(log.configUrl) }}</code>
        <button
          v-if="!isMaskedUrl(sanitizeConfigUrl(log.configUrl))"
          type="button"
          class="log-copy-btn"
          :class="{ 'is-copied': isCopied('config-url') }"
          :title="isCopied('config-url') ? t('已复制规则地址') : t('复制规则地址')"
          :aria-label="isCopied('config-url') ? t('已复制规则地址') : t('复制规则地址')"
          @click="copyText(sanitizeConfigUrl(log.configUrl), t('规则地址'), 'config-url')"
        >
          <Check v-if="isCopied('config-url')" class="h-3.5 w-3.5" />
          <Copy v-else class="h-3.5 w-3.5" />
          {{ isCopied("config-url") ? t("已复制") : t("复制") }}
        </button>
        <button
          v-else
          type="button"
          class="log-copy-btn"
          :title="t('解锁')"
          :aria-label="t('解锁')"
          @click="unlockMasked"
        >
          <Lock class="h-3.5 w-3.5" />
          {{ t("解锁") }}
        </button>
      </div>
    </section>

    <section v-if="log.userinfo" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--green"><Gauge class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("订阅流量") }}</h3>
      </header>
      <div class="log-stat-grid log-usage-grid">
        <div class="log-stat-cell log-tone--blue">
          <span class="log-stat-icon"><ArrowUp class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("上传") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.userinfo.upload ?? 0) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--teal">
          <span class="log-stat-icon"><ArrowDown class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("下载") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.userinfo.download ?? 0) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--violet">
          <span class="log-stat-icon"><Database class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("总量") }}</span>
            <span class="log-stat-value mono">{{ formatBytes(log.userinfo.total ?? 0) }}</span>
          </div>
        </div>
        <div class="log-stat-cell log-tone--amber">
          <span class="log-stat-icon"><CalendarClock class="h-3.5 w-3.5" /></span>
          <div class="log-stat-body">
            <span class="log-stat-label">{{ t("到期") }}</span>
            <span class="log-stat-value mono">{{ formatExpireUnix(log.userinfo.expire) }}</span>
          </div>
        </div>
      </div>
    </section>

    <section v-if="log.errorMessage" class="log-section">
      <header class="log-section-head">
        <span class="log-section-icon log-tone--rose"><CircleAlert class="h-3.5 w-3.5" /></span>
        <h3 class="log-section-title">{{ t("错误信息") }}</h3>
      </header>
      <pre class="log-error-text">{{ log.errorMessage }}</pre>
    </section>
  </div>
</template>

<style scoped>
.log-detail {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.5;
}

.log-summary {
  display: grid;
  gap: 10px;
  min-width: 0;
}
.log-summary-tags {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.log-status-code {
  margin-left: 2px;
  font-weight: 500;
  opacity: 0.72;
}
.log-stat-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  margin: 0;
  min-width: 0;
}
.log-tone--blue {
  --tone: var(--st-brand);
  --tone-soft: var(--st-brand-soft);
}
.log-tone--teal {
  --tone: var(--st-teal);
  --tone-soft: var(--st-teal-soft);
}
.log-tone--violet {
  --tone: var(--st-violet);
  --tone-soft: var(--st-violet-soft);
}
.log-tone--cyan {
  --tone: var(--st-cyan);
  --tone-soft: var(--st-cyan-soft);
}
.log-tone--amber {
  --tone: var(--st-warn);
  --tone-soft: var(--st-warn-soft);
}
.log-tone--green {
  --tone: var(--st-ok);
  --tone-soft: var(--st-ok-soft);
}
.log-tone--rose {
  --tone: var(--st-danger);
  --tone-soft: var(--st-danger-soft);
}
.log-stat-cell {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
}
.log-stat-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 26px;
  height: 26px;
  border: 1px solid color-mix(in srgb, var(--tone) 26%, transparent);
  border-radius: 7px;
  background: var(--tone-soft);
  color: var(--tone);
}
.log-stat-body {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.log-stat-label {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.35;
}
.log-stat-value {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.log-usage-grid {
  margin: 0;
}

.log-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}
.log-section-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.log-section-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 24px;
  height: 24px;
  border: 1px solid color-mix(in srgb, var(--tone) 26%, transparent);
  border-radius: 7px;
  background: var(--tone-soft);
  color: var(--tone);
}
.log-section-title {
  display: inline-flex;
  align-items: center;
  margin: 0;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.4;
}
.log-count {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  color: var(--st-ink-2);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
  font-variant-numeric: tabular-nums;
}
.log-section-hint {
  margin-left: auto;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}

.log-card {
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.log-matched {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-danger-soft) 68%, var(--st-bg));
}
.log-matched-icon {
  display: grid;
  flex: none;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-danger-soft) 80%, var(--st-bg));
  color: var(--st-danger);
}
.log-matched-copy {
  min-width: 0;
}
.log-matched-title {
  margin: 0;
  color: var(--st-danger);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
}
.log-matched-rule {
  margin: 6px 0 0 3px;
  padding-left: 10px;
  border-left: 2px solid color-mix(in srgb, var(--st-danger) 32%, transparent);
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.log-rule-type {
  display: inline-flex;
  align-items: center;
  margin-right: 5px;
  padding: 1px 6px;
  border-radius: 5px;
  background: color-mix(in srgb, var(--st-danger-soft) 76%, var(--st-bg));
  color: var(--st-danger);
  font-family: var(--st-font-body);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}

.log-attempt-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  min-width: 0;
  padding: 9px 12px;
}
.log-attempt-row + .log-attempt-row {
  border-top: 1px solid var(--st-line);
}
.log-attempt-index {
  flex: none;
  min-width: 20px;
  color: var(--st-ink-3);
  font-size: 11px;
}
.log-attempt-name {
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
  overflow-wrap: anywhere;
}
.log-attempt-metrics {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.log-attempt-error {
  flex: 0 0 calc(100% - 30px);
  margin-left: 30px;
  padding-left: 10px;
  border-left: 2px solid color-mix(in srgb, var(--st-danger) 30%, transparent);
  color: var(--st-danger);
  font-size: 11px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.log-request-card {
  display: grid;
}
.log-field-block {
  display: grid;
  gap: 6px;
  min-width: 0;
  padding: 12px 14px;
}
.log-field-block + .log-field-block {
  border-top: 1px solid var(--st-line);
}
.log-field-label {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.4;
}
.log-code-box {
  min-width: 0;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
}
.log-code-box--primary {
  border-color: color-mix(in srgb, var(--st-brand) 24%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand-soft) 22%, var(--st-bg));
}
.log-code-box--action {
  display: flex;
  align-items: flex-start;
  gap: 6px;
}
.log-code-box--action > .log-url-code {
  flex: 1 1 auto;
  min-width: 0;
  padding-top: 3px;
}
.log-url-code {
  display: block;
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.65;
  overflow-wrap: anywhere;
  word-break: break-word;
}
.log-field-hint {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
}
.log-inline-empty {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
}
.log-info-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px 16px;
  margin: 0;
  padding: 12px 14px;
  border-top: 1px solid var(--st-line);
}
.log-info-item {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.log-info-item dt {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.4;
}
.log-info-item dd {
  margin: 0;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
.log-info-item--wide {
  grid-column: 1 / -1;
}
.log-geo {
  margin-left: 6px;
  color: var(--st-ink-3);
  font-size: 11px;
}

.log-copy-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  min-height: 26px;
  padding: 0 6px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-copy-btn svg {
  color: var(--st-brand);
}
.log-copy-btn.is-copied,
.log-copy-btn.is-copied svg,
.log-text-btn.is-copied,
.log-text-btn.is-copied svg {
  color: var(--st-ok);
}
.log-copy-btn:focus-visible,
.log-text-btn:focus-visible,
.log-icon-btn:focus-visible,
.log-domain-chip:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
@media (hover: hover) and (pointer: fine) {
  .log-copy-btn:hover,
  .log-text-btn:hover,
  .log-icon-btn:hover {
    border-color: var(--st-line);
    background: var(--st-bg);
    color: var(--st-ink);
  }
  .log-text-btn--danger:hover,
  .log-icon-btn--danger:hover {
    border-color: color-mix(in srgb, var(--st-danger) 26%, var(--st-line));
    background: var(--st-danger-soft);
    color: var(--st-danger);
  }
  .log-domain-chip:hover {
    border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
    background: var(--st-danger-soft);
    color: var(--st-danger);
  }
}

.log-list-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-width: 0;
  padding: 9px 12px;
}
.log-list-row + .log-list-row,
.log-url-row + .log-url-row {
  border-top: 1px solid var(--st-line);
}
.log-list-main {
  min-width: 0;
  color: var(--st-ink);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.log-url-row {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 11px 12px;
}
.log-row-actions {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
}
.log-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-icon-btn--danger {
  color: var(--st-ink-3);
}
.log-text-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 28px;
  padding: 0 8px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-text-btn--danger:hover {
  color: var(--st-danger);
}

.log-domain-list {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
}
.log-domain-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 28px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font: inherit;
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.log-domain-chip svg {
  opacity: 0.7;
}

.log-code-card {
  padding: 12px 14px;
}
.log-empty-card {
  margin: 0;
  padding: 10px 12px;
  border: 1px dashed var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}
.log-error-text {
  margin: 0;
  padding: 12px 14px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-danger-soft) 68%, var(--st-bg));
  color: var(--st-danger);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.6;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

@media (max-width: 720px) {
  .log-stat-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
@media (max-width: 560px) {
  .log-detail {
    gap: 14px;
  }
  .log-info-grid {
    grid-template-columns: 1fr;
    gap: 10px;
  }
  .log-info-item--wide {
    grid-column: auto;
  }
  .log-section-hint {
    width: 100%;
    margin-left: 0;
  }
  .log-copy-btn,
  .log-text-btn,
  .log-domain-chip,
  .log-icon-btn {
    min-height: 34px;
  }
  .log-icon-btn {
    width: 34px;
    height: 34px;
  }
}
@media (prefers-reduced-motion: reduce) {
  .log-copy-btn,
  .log-text-btn,
  .log-icon-btn,
  .log-domain-chip {
    transition: none;
  }
}
</style>
