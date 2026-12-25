import { copyRemoteConfigTags, normalizeHexColor } from "./remoteConfig";
import type { RemoteConfigItem, RemoteConfigTag } from "./types";

export const REMOTE_CONFIG_TRANSFER_FORMAT = "subgate.remote-configs";
export const REMOTE_CONFIG_TRANSFER_VERSION = 1;
export const REMOTE_CONFIG_TRANSFER_MAX_ITEMS = 1000;
export const REMOTE_CONFIG_MAX_ITEMS = 300;
export const REMOTE_CONFIG_GROUP_MAX_CHARS = 40;
export const REMOTE_CONFIG_LABEL_MAX_CHARS = 120;
export const REMOTE_CONFIG_URL_MAX_CHARS = 1024;

export interface RemoteConfigTransferItem {
  label: string;
  url: string;
  tags: RemoteConfigTag[];
  isDefault: boolean;
  builtinId?: string;
  dynamicRuleId?: string;
}

export interface RemoteConfigTransferGroup {
  name: string;
  items: RemoteConfigTransferItem[];
}

export interface RemoteConfigTransferBundle {
  format: typeof REMOTE_CONFIG_TRANSFER_FORMAT;
  version: typeof REMOTE_CONFIG_TRANSFER_VERSION;
  exportedAt: number;
  groups: RemoteConfigTransferGroup[];
}

export type RemoteConfigImportParseErrorCode =
  | "invalid_json"
  | "invalid_format"
  | "empty"
  | "too_many";

export type RemoteConfigImportParseResult =
  | { ok: true; groups: RemoteConfigTransferGroup[]; totalItems: number }
  | { ok: false; code: RemoteConfigImportParseErrorCode };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function cleanTransferTags(raw: unknown): { ok: boolean; tags: RemoteConfigTag[] } {
  if (raw === undefined || raw === null) return { ok: true, tags: [] };
  if (!Array.isArray(raw) || raw.length > 100) return { ok: false, tags: [] };
  const tags: RemoteConfigTag[] = [];
  for (const entry of raw) {
    if (!isRecord(entry)) return { ok: false, tags: [] };
    const text = typeof entry.text === "string" ? entry.text : "";
    const color = typeof entry.color === "string" ? entry.color : "";
    tags.push({ text, color });
  }
  return { ok: true, tags };
}

function parseFlatItems(
  rawItems: unknown[],
): { ok: true; groups: RemoteConfigTransferGroup[] } | { ok: false } {
  const groups: RemoteConfigTransferGroup[] = [];
  const byName = new Map<string, RemoteConfigTransferGroup>();
  for (const raw of rawItems) {
    if (!isRecord(raw) || typeof raw.group !== "string" || typeof raw.label !== "string" || typeof raw.url !== "string") {
      return { ok: false };
    }
    const tags = cleanTransferTags(raw.tags);
    if (!tags.ok) return { ok: false };
    let group = byName.get(raw.group);
    if (!group) {
      group = { name: raw.group, items: [] };
      byName.set(raw.group, group);
      groups.push(group);
    }
    group.items.push({
      label: raw.label,
      url: raw.url,
      tags: tags.tags,
      isDefault: raw.isDefault === true,
      ...(typeof raw.builtinId === "string" && raw.builtinId.trim()
        ? { builtinId: raw.builtinId.trim() }
        : {}),
      ...(typeof raw.dynamicRuleId === "string" && raw.dynamicRuleId.trim()
        ? { dynamicRuleId: raw.dynamicRuleId.trim() }
        : {}),
    });
  }
  return { ok: true, groups };
}

function parseGroupsArray(
  rawGroups: unknown[],
): { ok: true; groups: RemoteConfigTransferGroup[] } | { ok: false } {
  const groups: RemoteConfigTransferGroup[] = [];
  for (const rawGroup of rawGroups) {
    if (!isRecord(rawGroup) || typeof rawGroup.name !== "string" || !Array.isArray(rawGroup.items)) {
      return { ok: false };
    }
    const items: RemoteConfigTransferItem[] = [];
    for (const rawItem of rawGroup.items) {
      if (!isRecord(rawItem) || typeof rawItem.label !== "string" || typeof rawItem.url !== "string") {
        return { ok: false };
      }
      const tags = cleanTransferTags(rawItem.tags);
      if (!tags.ok) return { ok: false };
      items.push({
        label: rawItem.label,
        url: rawItem.url,
        tags: tags.tags,
        isDefault: rawItem.isDefault === true,
        ...(typeof rawItem.builtinId === "string" && rawItem.builtinId.trim()
          ? { builtinId: rawItem.builtinId.trim() }
          : {}),
        ...(typeof rawItem.dynamicRuleId === "string" && rawItem.dynamicRuleId.trim()
          ? { dynamicRuleId: rawItem.dynamicRuleId.trim() }
          : {}),
      });
    }
    if (items.length > 0) groups.push({ name: rawGroup.name, items });
  }
  return { ok: true, groups };
}

export function parseRemoteConfigTransferValue(value: unknown): RemoteConfigImportParseResult {
  let parsed: { ok: true; groups: RemoteConfigTransferGroup[] } | { ok: false };
  if (Array.isArray(value)) {
    parsed = parseFlatItems(value);
  } else if (isRecord(value)) {
    if (value.format !== undefined) {
      if (value.format !== REMOTE_CONFIG_TRANSFER_FORMAT) return { ok: false, code: "invalid_format" };
      if (typeof value.version === "number" && value.version > REMOTE_CONFIG_TRANSFER_VERSION) {
        return { ok: false, code: "invalid_format" };
      }
    }
    if (Array.isArray(value.groups)) parsed = parseGroupsArray(value.groups);
    else if (Array.isArray(value.items)) parsed = parseFlatItems(value.items);
    else return { ok: false, code: "invalid_format" };
  } else {
    return { ok: false, code: "invalid_format" };
  }
  if (!parsed.ok) return { ok: false, code: "invalid_format" };
  const totalItems = parsed.groups.reduce((sum, group) => sum + group.items.length, 0);
  if (totalItems === 0) return { ok: false, code: "empty" };
  if (totalItems > REMOTE_CONFIG_TRANSFER_MAX_ITEMS) return { ok: false, code: "too_many" };
  return { ok: true, groups: parsed.groups, totalItems };
}

export function parseRemoteConfigTransferText(text: string): RemoteConfigImportParseResult {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return { ok: false, code: "invalid_json" };
  }
  return parseRemoteConfigTransferValue(value);
}

export function buildRemoteConfigTransferBundle(
  items: RemoteConfigItem[],
  selectedIndexes?: Iterable<number>,
  exportedAt = Date.now(),
): RemoteConfigTransferBundle {
  const selected = selectedIndexes ? new Set(selectedIndexes) : null;
  const groups: RemoteConfigTransferGroup[] = [];
  const byName = new Map<string, RemoteConfigTransferGroup>();
  items.forEach((item, index) => {
    if (selected && !selected.has(index)) return;
    const name = item.group.trim();
    let group = byName.get(name);
    if (!group) {
      group = { name, items: [] };
      byName.set(name, group);
      groups.push(group);
    }
    group.items.push({
      label: item.label.trim(),
      url: item.url.trim(),
      tags: copyRemoteConfigTags(item.tags).map((tag) => ({
        text: tag.text.trim(),
        color: normalizeHexColor(tag.color) ?? tag.color.trim(),
      })),
      isDefault: Boolean(item.isDefault),
      ...(item.builtinId ? { builtinId: item.builtinId } : {}),
      ...(item.dynamicRuleId ? { dynamicRuleId: item.dynamicRuleId } : {}),
    });
  });
  return {
    format: REMOTE_CONFIG_TRANSFER_FORMAT,
    version: REMOTE_CONFIG_TRANSFER_VERSION,
    exportedAt,
    groups,
  };
}

export function countRemoteConfigTransferItems(groups: RemoteConfigTransferGroup[]): number {
  return groups.reduce((sum, group) => sum + group.items.length, 0);
}

export function remoteConfigTransferFilename(date = new Date()): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `subgate-remote-configs-${date.getFullYear()}${pad(date.getMonth() + 1)}${pad(date.getDate())}-${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}.json`;
}
