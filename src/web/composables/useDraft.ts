import { computed, reactive, ref } from "vue";

function normalize(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(normalize);
  if (value !== null && typeof value === "object") {
    const source = value as Record<string, unknown>;
    const result: Record<string, unknown> = {};
    for (const key of Object.keys(source).sort()) {
      result[key] = normalize(source[key]);
    }
    return result;
  }
  return value;
}

/** Stable serialization so key order never produces false dirty states. */
export function stableSerialize(value: unknown): string {
  return JSON.stringify(normalize(value));
}

function cloneValue<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

/**
 * Draft-based form state with an explicit saved baseline.
 * - dirty: current draft differs from the saved baseline
 * - dirtyKeys / dirtyCount: top-level fields that changed
 * - commit: use the server response as the new saved baseline
 * - reset: discard local edits and restore the saved baseline
 * - rebase: update the baseline without touching local edits
 */
export function useDraft<T extends object>(initial: T) {
  const baseline = ref(stableSerialize(initial));
  const draft = reactive(cloneValue(initial)) as T;
  const serialized = computed(() => stableSerialize(draft));
  const dirty = computed(() => serialized.value !== baseline.value);

  const dirtyKeys = computed<string[]>(() => {
    if (!dirty.value) return [];
    const base = JSON.parse(baseline.value) as Record<string, unknown>;
    const current = JSON.parse(serialized.value) as Record<string, unknown>;
    const keys = new Set([...Object.keys(base), ...Object.keys(current)]);
    return [...keys].filter(
      (key) => JSON.stringify(base[key]) !== JSON.stringify(current[key]),
    );
  });

  const dirtyCount = computed(() => dirtyKeys.value.length);

  function replaceDraft(next: T) {
    const target = draft as Record<string, unknown>;
    for (const key of Object.keys(target)) {
      if (!(key in next)) delete target[key];
    }
    Object.assign(draft, cloneValue(next));
  }

  function commit(next: T) {
    baseline.value = stableSerialize(next);
    replaceDraft(next);
  }

  function reset() {
    replaceDraft(JSON.parse(baseline.value) as T);
  }

  function rebase(next: T) {
    baseline.value = stableSerialize(next);
  }

  return { draft, dirty, dirtyKeys, dirtyCount, commit, reset, rebase };
}
