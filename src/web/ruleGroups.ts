import type { RuleEntrySpec, RuleGroupSpec, RuleSpec } from "@shared/types";

/**
 * 静态分组编排：删除策略组时同步清理规则目标与其他分组成员引用。
 * - retarget：引用该组的规则改为原组首个可引用成员（找不到时 DIRECT）
 * - direct：引用该组的规则改为 DIRECT
 * - delete：删除引用该组的普通规则；FINAL / MATCH 仍保留并指向回退目标
 */
export type GroupRemovalStrategy = "retarget" | "direct" | "delete";

export interface GroupRemovalImpact {
  groups: string[];
  entriesRetargeted: number;
  entriesRemoved: number;
  membersRemoved: number;
  targets: Record<string, string>;
}

export interface GroupRemovalPlan {
  spec: RuleSpec;
  impact: GroupRemovalImpact;
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function groupReference(member: string): string | null {
  const value = member.trim();
  if (!value.startsWith("[]")) return null;
  const name = value.slice(2).trim();
  return name || null;
}

function isFinalEntry(entry: RuleEntrySpec): boolean {
  const value = entry.value.trim().replace(/^\[\]/, "");
  return /^(FINAL|MATCH)(?:\s|,|$)/i.test(value);
}

function resolveFallback(
  name: string,
  groups: Map<string, RuleGroupSpec>,
  removed: Set<string>,
  visiting: Set<string>,
): string {
  if (visiting.has(name)) return "DIRECT";
  visiting.add(name);
  const group = groups.get(name);
  if (!group || group.kind.trim().toLowerCase() !== "select") return "DIRECT";
  for (const member of group.members) {
    const reference = groupReference(member);
    if (!reference) continue;
    if (reference === "DIRECT" || reference === "REJECT" || reference === "PASS") {
      return reference;
    }
    if (removed.has(reference)) {
      const nested = resolveFallback(reference, groups, removed, visiting);
      if (nested) return nested;
      continue;
    }
    return reference;
  }
  return "DIRECT";
}

function removalImpact(groups: string[]): GroupRemovalImpact {
  return {
    groups,
    entriesRetargeted: 0,
    entriesRemoved: 0,
    membersRemoved: 0,
    targets: {},
  };
}

export function planGroupRemoval(
  spec: RuleSpec,
  names: string[],
  strategy: GroupRemovalStrategy,
): GroupRemovalPlan {
  const removed = new Set(names.map((name) => name.trim()).filter(Boolean));
  const next = clone(spec);
  const impact = removalImpact([...removed]);
  if (removed.size === 0) return { spec: next, impact };

  const groups = new Map<string, RuleGroupSpec>();
  for (const group of spec.groups) {
    const name = group.name.trim();
    if (name) groups.set(name, group);
  }
  for (const name of removed) {
    impact.targets[name] = resolveFallback(name, groups, removed, new Set());
  }

  const entries: RuleEntrySpec[] = [];
  for (const entry of next.entries) {
    const target = entry.target.trim();
    if (!removed.has(target)) {
      entries.push(entry);
      continue;
    }
    const fallback = impact.targets[target] ?? "DIRECT";
    if (strategy === "delete" && !isFinalEntry(entry)) {
      impact.entriesRemoved += 1;
      continue;
    }
    entry.target = strategy === "direct" ? "DIRECT" : fallback;
    impact.entriesRetargeted += 1;
    entries.push(entry);
  }
  next.entries = entries;

  const remaining: RuleGroupSpec[] = [];
  for (const group of next.groups) {
    if (removed.has(group.name.trim())) continue;
    const before = group.members.length;
    group.members = group.members.filter((member) => {
      const reference = groupReference(member);
      return !(reference && removed.has(reference));
    });
    impact.membersRemoved += before - group.members.length;

    if (group.raw) {
      const segments = group.raw.split("`");
      const kept = segments.filter((segment) => {
        const reference = groupReference(segment);
        return !(reference && removed.has(reference));
      });
      if (kept.length !== segments.length) group.raw = kept.join("`");
    }
    remaining.push(group);
  }
  next.groups = remaining;

  return { spec: next, impact };
}
