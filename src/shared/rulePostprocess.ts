import type {
  RegionAliasRule,
  RegionGroupTemplateProfile,
  RulePostprocessProfile,
  SelectorPolicyProfile,
} from "./types";

export const RULE_POSTPROCESS_SHARE_FORMAT = "subgate.rule-postprocess";
export const RULE_POSTPROCESS_SHARE_VERSION = 1;

export interface RulePostprocessShareOptions {
  regionPolicyGeoFallback: boolean;
  regionPolicyConflict: string;
  regionPriority: string[];
}

export interface RulePostprocessShareDocument {
  format: typeof RULE_POSTPROCESS_SHARE_FORMAT;
  version: number;
  exportedAt: string;
  profile: RulePostprocessProfile;
  options: RulePostprocessShareOptions;
}

export type RulePostprocessShareErrorCode =
  | "invalid_json"
  | "unsupported_format"
  | "unsupported_version"
  | "missing_profile";

export type RulePostprocessShareParseResult =
  | {
      ok: true;
      profile: unknown;
      options: Partial<RulePostprocessShareOptions>;
    }
  | { ok: false; code: RulePostprocessShareErrorCode };

function asRecord(value: unknown): Record<string, unknown> | null {
  if (value !== null && typeof value === "object" && !Array.isArray(value)) {
    return value as Record<string, unknown>;
  }
  return null;
}

function stringOr(value: unknown, fallback: string): string {
  return typeof value === "string" ? value : fallback;
}

function boolOr(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

function numberOr(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

function stringArrayOr(value: unknown, fallback: string[]): string[] {
  if (!Array.isArray(value)) return [...fallback];
  return value.filter((item): item is string => typeof item === "string");
}

function cloneSelectors(selectors: SelectorPolicyProfile): SelectorPolicyProfile {
  const preferred: Record<string, string[]> = {};
  for (const [selector, codes] of Object.entries(selectors.preferred ?? {})) {
    preferred[selector] = Array.isArray(codes) ? [...codes] : [];
  }
  return {
    all: [...(selectors.all ?? [])],
    regions: [...(selectors.regions ?? [])],
    append: [...(selectors.append ?? [])],
    keep: [...(selectors.keep ?? [])],
    none: [...(selectors.none ?? [])],
    preferred,
  };
}

export function cloneRulePostprocessProfile(profile: RulePostprocessProfile): RulePostprocessProfile {
  return {
    baseSource: profile.baseSource,
    upstreamUrl: profile.upstreamUrl,
    regionNamingFormat: profile.regionNamingFormat,
    regionFallbackName: profile.regionFallbackName,
    regionFallbackEnabled: profile.regionFallbackEnabled,
    regionPruneUnused: profile.regionPruneUnused,
    regionGroupTemplate: { ...profile.regionGroupTemplate },
    regionSelectors: cloneSelectors(profile.regionSelectors),
    regionAliases: (profile.regionAliases ?? []).map((item) => ({ ...item })),
    extraRules: [...(profile.extraRules ?? [])],
    removedGroups: [...(profile.removedGroups ?? [])],
    dropDirectOnlyGroups: profile.dropDirectOnlyGroups === true,
  };
}

export function buildRulePostprocessShareDocument(
  profile: RulePostprocessProfile,
  options: RulePostprocessShareOptions,
  exportedAt: string = new Date().toISOString(),
): RulePostprocessShareDocument {
  return {
    format: RULE_POSTPROCESS_SHARE_FORMAT,
    version: RULE_POSTPROCESS_SHARE_VERSION,
    exportedAt,
    profile: cloneRulePostprocessProfile(profile),
    options: {
      regionPolicyGeoFallback: Boolean(options.regionPolicyGeoFallback),
      regionPolicyConflict: options.regionPolicyConflict,
      regionPriority: [...options.regionPriority],
    },
  };
}

export function parseRulePostprocessShare(raw: string): RulePostprocessShareParseResult {
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return { ok: false, code: "invalid_json" };
  }
  const root = asRecord(data);
  if (!root) return { ok: false, code: "unsupported_format" };

  let rawProfile: unknown;
  let rawOptions: unknown;
  if ("format" in root) {
    if (root.format !== RULE_POSTPROCESS_SHARE_FORMAT) {
      return { ok: false, code: "unsupported_format" };
    }
    if (root.version !== RULE_POSTPROCESS_SHARE_VERSION) {
      return { ok: false, code: "unsupported_version" };
    }
    rawProfile = root.profile;
    rawOptions = root.options;
    if (!asRecord(rawProfile)) return { ok: false, code: "missing_profile" };
  } else {
    const profileKeys = [
      "baseSource",
      "upstreamUrl",
      "regionNamingFormat",
      "regionFallbackName",
      "regionFallbackEnabled",
      "regionPruneUnused",
      "regionGroupTemplate",
      "regionSelectors",
      "regionAliases",
      "extraRules",
    ];
    if (!profileKeys.some((key) => key in root)) {
      return { ok: false, code: "unsupported_format" };
    }
    rawProfile = root;
  }

  const options: Partial<RulePostprocessShareOptions> = {};
  const optionsRecord = asRecord(rawOptions);
  if (optionsRecord) {
    if (typeof optionsRecord.regionPolicyGeoFallback === "boolean") {
      options.regionPolicyGeoFallback = optionsRecord.regionPolicyGeoFallback;
    }
    if (
      optionsRecord.regionPolicyConflict === "name_first" ||
      optionsRecord.regionPolicyConflict === "geo_first"
    ) {
      options.regionPolicyConflict = optionsRecord.regionPolicyConflict;
    }
    if (Array.isArray(optionsRecord.regionPriority)) {
      options.regionPriority = optionsRecord.regionPriority.filter(
        (item): item is string => typeof item === "string",
      );
    }
  }
  return { ok: true, profile: rawProfile, options };
}

function mergeTemplate(
  raw: unknown,
  fallback: RegionGroupTemplateProfile,
): RegionGroupTemplateProfile {
  const record = asRecord(raw);
  if (!record) return { ...fallback };
  const timeout = "timeout" in record
    ? typeof record.timeout === "number" && Number.isFinite(record.timeout)
      ? record.timeout
      : null
    : fallback.timeout ?? null;
  return {
    type: stringOr(record.type ?? record.kind, fallback.type),
    url: stringOr(record.url, fallback.url),
    interval: numberOr(record.interval, fallback.interval),
    timeout,
    tolerance: numberOr(record.tolerance, fallback.tolerance),
  };
}

function mergeSelectors(raw: unknown, fallback: SelectorPolicyProfile): SelectorPolicyProfile {
  const base = cloneSelectors(fallback);
  const record = asRecord(raw);
  if (!record) return base;
  let preferred = base.preferred;
  const preferredRecord = asRecord(record.preferred);
  if (preferredRecord) {
    preferred = {};
    for (const [selector, codes] of Object.entries(preferredRecord)) {
      if (!selector.trim()) continue;
      preferred[selector] = Array.isArray(codes)
        ? codes.filter((code): code is string => typeof code === "string")
        : [];
    }
  }
  return {
    all: stringArrayOr(record.all, base.all),
    regions: stringArrayOr(record.regions, base.regions),
    append: stringArrayOr(record.append, base.append),
    keep: stringArrayOr(record.keep, base.keep),
    none: stringArrayOr(record.none, base.none),
    preferred,
  };
}

function mergeAliases(raw: unknown, fallback: RegionAliasRule[]): RegionAliasRule[] {
  if (!Array.isArray(raw)) return fallback.map((item) => ({ ...item }));
  const out: RegionAliasRule[] = [];
  for (const item of raw) {
    const record = asRecord(item);
    if (!record) continue;
    const token = typeof record.token === "string" ? record.token : "";
    const iso2 = typeof record.iso2 === "string" ? record.iso2.toUpperCase() : "";
    if (!token.trim() && !iso2.trim()) continue;
    out.push({ token, iso2 });
  }
  return out;
}

/** Merge an imported profile over tracked defaults so partial documents stay editable. */
export function mergeRulePostprocessProfile(
  raw: unknown,
  defaults: RulePostprocessProfile,
): RulePostprocessProfile {
  const base = cloneRulePostprocessProfile(defaults);
  const record = asRecord(raw);
  if (!record) return base;
  return {
    baseSource: stringOr(record.baseSource, base.baseSource),
    upstreamUrl: stringOr(record.upstreamUrl, base.upstreamUrl),
    regionNamingFormat: stringOr(record.regionNamingFormat, base.regionNamingFormat),
    regionFallbackName: stringOr(record.regionFallbackName, base.regionFallbackName),
    regionFallbackEnabled: boolOr(record.regionFallbackEnabled, base.regionFallbackEnabled),
    regionPruneUnused: boolOr(record.regionPruneUnused, base.regionPruneUnused),
    regionGroupTemplate: mergeTemplate(record.regionGroupTemplate, base.regionGroupTemplate),
    regionSelectors: mergeSelectors(record.regionSelectors, base.regionSelectors),
    regionAliases: mergeAliases(record.regionAliases, base.regionAliases),
    extraRules: stringArrayOr(record.extraRules, base.extraRules),
    removedGroups: stringArrayOr(record.removedGroups, base.removedGroups),
    dropDirectOnlyGroups: boolOr(record.dropDirectOnlyGroups, base.dropDirectOnlyGroups),
  };
}
