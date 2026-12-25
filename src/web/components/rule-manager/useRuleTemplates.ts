import { computed, ref } from "vue";
import {
  RULE_TEMPLATE_PACKS,
  templatePackDesc,
  templatePackLabel,
  type RuleTemplatePack,
} from "./ruleStudio";

export type TemplateTargetHint = "proxy" | "direct" | "reject";

export interface EditableTemplatePack {
  id: string;
  label: string;
  description: string;
  defaultTargetHint: TemplateTargetHint;
  rules: string[];
  isPreset: boolean;
  isModified: boolean;
}

interface TemplateStoreState {
  deletedPresetIds: string[];
  presetOverrides: Record<
    string,
    {
      label: string;
      description: string;
      defaultTargetHint: TemplateTargetHint;
      rules: string[];
    }
  >;
  customPacks: Array<{
    id: string;
    label: string;
    description: string;
    defaultTargetHint: TemplateTargetHint;
    rules: string[];
  }>;
}

const STORAGE_KEY = "sg_rule_template_store_v1";

function emptyStore(): TemplateStoreState {
  return {
    deletedPresetIds: [],
    presetOverrides: {},
    customPacks: [],
  };
}

function loadStore(): TemplateStoreState {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return emptyStore();
    const parsed = JSON.parse(raw) as Partial<TemplateStoreState>;
    return {
      deletedPresetIds: Array.isArray(parsed.deletedPresetIds) ? parsed.deletedPresetIds : [],
      presetOverrides: parsed.presetOverrides && typeof parsed.presetOverrides === "object"
        ? parsed.presetOverrides
        : {},
      customPacks: Array.isArray(parsed.customPacks) ? parsed.customPacks : [],
    };
  } catch {
    return emptyStore();
  }
}

function saveStore(state: TemplateStoreState) {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {
    // ignore storage quota errors
  }
}

function presetToEditable(pack: RuleTemplatePack): EditableTemplatePack {
  return {
    id: pack.id,
    label: templatePackLabel(pack),
    description: templatePackDesc(pack),
    defaultTargetHint: pack.defaultTargetHint,
    rules: [...pack.rules],
    isPreset: true,
    isModified: false,
  };
}

export function useRuleTemplates() {
  const state = ref<TemplateStoreState>(loadStore());

  function commit() {
    saveStore(state.value);
  }

  const packs = computed<EditableTemplatePack[]>(() => {
    const deleted = new Set(state.value.deletedPresetIds);
    const presets: EditableTemplatePack[] = [];
    for (const preset of RULE_TEMPLATE_PACKS) {
      if (deleted.has(preset.id)) continue;
      const override = state.value.presetOverrides[preset.id];
      if (override) {
        presets.push({
          id: preset.id,
          label: override.label,
          description: override.description,
          defaultTargetHint: override.defaultTargetHint,
          rules: [...override.rules],
          isPreset: true,
          isModified: true,
        });
      } else {
        presets.push(presetToEditable(preset));
      }
    }
    const customs: EditableTemplatePack[] = state.value.customPacks.map((item) => ({
      ...item,
      rules: [...item.rules],
      isPreset: false,
      isModified: false,
    }));
    return [...presets, ...customs];
  });

  const deletedPresets = computed<EditableTemplatePack[]>(() => {
    const deleted = new Set(state.value.deletedPresetIds);
    return RULE_TEMPLATE_PACKS.filter((p) => deleted.has(p.id)).map(presetToEditable);
  });

  function createPack(input: {
    label: string;
    description: string;
    defaultTargetHint: TemplateTargetHint;
    rules: string[];
  }) {
    const id = `tpl-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
    state.value.customPacks.push({
      id,
      label: input.label.trim(),
      description: input.description.trim(),
      defaultTargetHint: input.defaultTargetHint,
      rules: [...input.rules],
    });
    commit();
  }

  function updatePack(
    id: string,
    input: {
      label: string;
      description: string;
      defaultTargetHint: TemplateTargetHint;
      rules: string[];
    },
  ) {
    const isPreset = RULE_TEMPLATE_PACKS.some((p) => p.id === id);
    if (isPreset) {
      state.value.presetOverrides[id] = {
        label: input.label.trim(),
        description: input.description.trim(),
        defaultTargetHint: input.defaultTargetHint,
        rules: [...input.rules],
      };
      commit();
      return;
    }
    const target = state.value.customPacks.find((p) => p.id === id);
    if (target) {
      target.label = input.label.trim();
      target.description = input.description.trim();
      target.defaultTargetHint = input.defaultTargetHint;
      target.rules = [...input.rules];
      commit();
    }
  }

  function deletePack(id: string) {
    const isPreset = RULE_TEMPLATE_PACKS.some((p) => p.id === id);
    if (isPreset) {
      if (!state.value.deletedPresetIds.includes(id)) {
        state.value.deletedPresetIds.push(id);
      }
      commit();
      return;
    }
    state.value.customPacks = state.value.customPacks.filter((p) => p.id !== id);
    commit();
  }

  function restorePreset(id: string) {
    state.value.deletedPresetIds = state.value.deletedPresetIds.filter((pid) => pid !== id);
    delete state.value.presetOverrides[id];
    commit();
  }

  function restoreAllPresets() {
    state.value.deletedPresetIds = [];
    state.value.presetOverrides = {};
    commit();
  }

  return {
    packs,
    deletedPresets,
    createPack,
    updatePack,
    deletePack,
    restorePreset,
    restoreAllPresets,
  };
}
