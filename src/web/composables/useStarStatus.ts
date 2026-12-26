import type { StarGateStatus } from "@shared/types";
import { ref } from "vue";
import { api } from "../api";

export const STAR_STATUS_EVENT = "sg-star-status-changed";
export const PRIVACY_MASK_EVENT = "sg-privacy-mask-changed";

const starStatus = ref<StarGateStatus | null>(null);
let inflight: Promise<StarGateStatus | null> | null = null;

export function setStarStatus(next: StarGateStatus | null) {
  starStatus.value = next;
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(STAR_STATUS_EVENT, { detail: next }));
  }
}

export async function loadStarStatus(): Promise<StarGateStatus | null> {
  if (inflight) return inflight;
  inflight = api
    .starStatus()
    .then((next) => {
      starStatus.value = next;
      return next;
    })
    .catch(() => starStatus.value)
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

export function useStarStatus() {
  return {
    starStatus,
    loadStarStatus,
    setStarStatus,
  };
}
