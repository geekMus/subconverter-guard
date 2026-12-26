import { t } from "@shared/i18n";
import type { StarGateStatus } from "@shared/types";
import { computed, ref } from "vue";
import { api } from "../api";

export const STAR_STATUS_EVENT = "sg-star-status-changed";
export const URL_MASK_EVENT = "sg-url-mask-changed";
export const OPEN_STAR_VERIFY_EVENT = "sg-open-star-verify";

export const MASK_BULLET = "•••";

export function isMaskedUrl(value: string | null | undefined): boolean {
  return Boolean(value && value.includes(MASK_BULLET));
}

const starStatus = ref<StarGateStatus | null>(null);
const maskSubscriptionUrls = ref(true);
const subscriptionUrlsMasked = ref(true);
let pendingAfterVerify: (() => void) | null = null;
let inflight: Promise<StarGateStatus | null> | null = null;

const isStarVerified = computed(() => {
  const session = starStatus.value?.session;
  return Boolean(session && (session.starred || session.ownerExempt));
});

export function applyMaskState(configured: boolean, effective: boolean) {
  maskSubscriptionUrls.value = configured;
  subscriptionUrlsMasked.value = effective;
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(URL_MASK_EVENT, { detail: { masked: configured, effectiveMasked: effective } }));
  }
}

export function setStarStatus(next: StarGateStatus | null) {
  starStatus.value = next;
  if (next) {
    maskSubscriptionUrls.value = next.maskSubscriptionUrls;
    subscriptionUrlsMasked.value = next.subscriptionUrlsMasked;
  }
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(STAR_STATUS_EVENT, { detail: next }));
    window.dispatchEvent(
      new CustomEvent(URL_MASK_EVENT, {
        detail: {
          masked: maskSubscriptionUrls.value,
          effectiveMasked: subscriptionUrlsMasked.value,
        },
      }),
    );
  }
}

export async function loadStarStatus(): Promise<StarGateStatus | null> {
  if (inflight) return inflight;
  inflight = api
    .starStatus()
    .then((next) => {
      setStarStatus(next);
      return next;
    })
    .catch(() => starStatus.value)
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

export function requestOpenStarVerify(onVerified?: () => void) {
  pendingAfterVerify = onVerified ?? null;
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(OPEN_STAR_VERIFY_EVENT));
  }
}

export function consumeAfterVerifyCallback(): (() => void) | null {
  const cb = pendingAfterVerify;
  pendingAfterVerify = null;
  return cb;
}

export function clearAfterVerifyCallback() {
  pendingAfterVerify = null;
}

export async function unlockSubscriptionUrls(
  notify?: (msg: string, tone?: "ok" | "err") => void,
): Promise<void> {
  const doUnmask = async () => {
    try {
      const res = await api.setSubscriptionUrlMask(false);
      applyMaskState(res.masked, res.effectiveMasked);
      if (!res.effectiveMasked) {
        notify?.(t("已关闭订阅地址脱敏，现在可查看完整地址"), "ok");
      }
    } catch (err) {
      notify?.(err instanceof Error ? err.message : t("操作失败"), "err");
    }
  };
  if (isStarVerified.value) {
    await doUnmask();
    return;
  }
  requestOpenStarVerify(() => {
    void doUnmask();
  });
}

export function useStarStatus() {
  return {
    starStatus,
    maskSubscriptionUrls,
    subscriptionUrlsMasked,
    isStarVerified,
    loadStarStatus,
    setStarStatus,
    applyMaskState,
    requestOpenStarVerify,
    unlockSubscriptionUrls,
  };
}
