export const part25: Record<string, string> = {
  "可直接输入 http(s) 规则地址；不会自动选中默认规则。":
    "Enter an http(s) rule URL directly; no default rule is selected.",
  "规则检验工具": "Rule Inspection Tool",
  "或粘贴规则内容": "Or paste rule content",
  "支持 Subconverter / ACL4SSR INI、Clash YAML（含 rules 与 proxy-groups）以及逐行规则列表，内容上限 1 MB":
    "Supports Subconverter / ACL4SSR INI, Clash YAML (with rules and proxy-groups) and line-based rule lists; content limit 1 MB",
  "删除分组": "Delete group",
  "删除分组「{name}」": "Delete group \"{name}\"",
  "删除策略组「{name}」？": "Delete proxy group \"{name}\"?",
  "删除策略组": "Delete proxy group",
  "删除后会从规则定义、规则目标与其他策略组成员中清理该组。":
    "The group is removed from the rule definition, rule targets and members of other groups.",
  "引用规则 {entries} 条，其他分组成员引用 {members} 处。":
    "{entries} rule target(s) and {members} member reference(s) will be cleaned.",
  "规则目标将回退到「{target}」。": "Rule targets will fall back to \"{target}\".",
  "引用规则处理方式": "How to handle referencing rules",
  "保留分流（推荐）": "Preserve routing (recommended)",
  "把引用该组的规则指向原组首个可引用成员；找不到时使用 DIRECT。":
    "Point rules that reference the group at its first referenceable member; use DIRECT when none exists.",
  "改为 DIRECT": "Change to DIRECT",
  "保留规则主体，但目标统一改为 DIRECT。": "Keep the rules but point every target at DIRECT.",
  "一并删除规则": "Delete referencing rules",
  "删除引用该组的普通规则；FINAL / MATCH 仍保留并指向回退目标。":
    "Delete regular rules that reference the group; FINAL / MATCH is kept and points at the fallback target.",
  "已删除策略组「{name}」：调整 {entries} 条规则，清理 {members} 处成员引用":
    "Deleted proxy group \"{name}\": updated {entries} rule(s), cleaned {members} member reference(s)",
  "移除策略组": "Remove proxy groups",
  "在 Clash / Mihomo 输出中移除指定策略组，并把引用它的规则回退到组内首个成员；支持 * 通配符，每行一个。":
    "Remove matching proxy groups from Clash / Mihomo output and point referencing rules at the group's first member; one per line, * wildcard supported.",
  "移除策略组名称": "Proxy groups to remove",
  "例如：📺 哔哩哔哩": "e.g. 📺 Bilibili",
  "仅影响 Clash / Mihomo 输出，静态规则内容保持不变；留空表示不移除。":
    "Only affects Clash / Mihomo output; the static rule content stays unchanged. Leave blank to remove nothing.",
  "以下为来源规则的静态策略组定义，可直接删除分组并处理引用；运行时的地区分组、自动选择与兜底组由动态能力按实际节点生成":
    "Static proxy groups from the source rule can be deleted with their references handled; runtime region groups, auto-select and fallback groups are generated from actual nodes by dynamic capabilities.",
  "删除后会从规则定义、规则目标与其他策略组成员中清理该组；保存并发布后生效。":
    "The group is removed from the rule definition, rule targets and members of other groups; save and publish to apply.",
  "恢复预设规则": "Restore preset rule",
  "恢复预设规则？": "Restore the preset rule?",
  "将按内置模板重置「基于 CM_Online_Full_CF 动态增强规则」的内容，并重新加入规则配置；你对这条规则的修改会被覆盖。":
    "This resets \"CM_Online_Full_CF-based Dynamic Enhancement Rule\" to the built-in template and adds it back to the rule configs; your edits to this rule will be overwritten.",
  "预设规则已恢复": "Preset rule restored",
  "删除「{name}」后，关联的规则配置项也会一并移除；之后可以通过「恢复预设规则」找回。":
    "Deleting \"{name}\" also removes its rule-config entry; you can bring it back later with Restore preset rule.",
};
