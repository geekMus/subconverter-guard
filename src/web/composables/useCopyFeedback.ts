import { onBeforeUnmount, reactive } from "vue";

const DEFAULT_DURATION_MS = 2000;

/**
 * Tracks short-lived copy success feedback per logical button key.
 * Timers are cleaned up on unmount and when the same key is triggered again.
 */
export function useCopyFeedback(durationMs = DEFAULT_DURATION_MS) {
  const copiedKeys = reactive<Record<string, boolean>>({});
  const timers = new Map<string, ReturnType<typeof setTimeout>>();

  function isCopied(key: string): boolean {
    return copiedKeys[key] === true;
  }

  function markCopied(key: string): void {
    if (!key) return;
    const previous = timers.get(key);
    if (previous !== undefined) clearTimeout(previous);
    copiedKeys[key] = true;
    timers.set(
      key,
      setTimeout(() => {
        delete copiedKeys[key];
        timers.delete(key);
      }, durationMs),
    );
  }

  function clearCopyFeedback(): void {
    for (const timer of timers.values()) clearTimeout(timer);
    timers.clear();
    for (const key of Object.keys(copiedKeys)) delete copiedKeys[key];
  }

  onBeforeUnmount(clearCopyFeedback);

  return { isCopied, markCopied, clearCopyFeedback };
}
