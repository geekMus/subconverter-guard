# 规则编排与规则引擎

本文说明 Subgate 的规则编排模型、静态与动态能力边界，以及社区常见写法如何映射到当前实现。

## 1. 社区常见写法

- **subconverter 外部配置（INI）**：`[custom]` 中通过 `ruleset=策略组,规则地址` 定义“规则 → 目标组”，通过 `custom_proxy_group=组名`类型`成员` 定义策略组；规则顺序决定匹配优先级，策略组名称必须与规则目标完全一致。ACL4SSR 的在线配置就是这一格式的典型实现。参考：[subconverter 外部配置说明](https://acl4ssr.org/subconverter-external-config)。
- **Clash / Mihomo**：`proxy-groups` 支持 `include-all`、`include-all-proxies`、`use`、`filter`、`exclude-filter` 等字段，从节点集合动态生成组；`rules` 支持 `SUB-RULE`、`RULE-SET` 与 `rule-providers`。参考：[Mihomo 代理组](https://wiki.metacubex.one/config/proxy-groups/)、[路由规则](https://wiki.metacubex.one/config/rules)。
- **Sub-Store**：以脚本方式重写 `proxy-groups`、`rules` 与节点，适合做“基于现有订阅的二次编排”。参考：[Sub Store Rules Script](https://github.com/Cranberrycrisp/Sub-Store-Rule)。
- **共性**：社区没有统一的“规则引擎”规范，实际做法是“基础规则 + 分层变换”：先解析来源规则，再按目标客户端重写策略组、规则目标与动态组。

## 2. Subgate 的分层模型

```text
来源规则（内置 / 远程 / 手动）
  → 结构化 RuleSpec（entries / groups / options）
  → 静态编排（删除分组、清理引用、改写目标）
  → render_ini_from_spec
  → subconverter
  → 动态后处理（地区组、选择器、移除策略组、追加规则）
  → 客户端配置
```

- **静态编排**修改 `dynamicRules[].spec`，保存后对使用该规则的所有目标生效。
- **动态编排**修改 `dynamicRules[].profile`，在网关处理 Clash / Mihomo 响应时应用，不改变静态规则内容。
- 两层可以叠加：例如先静态删除“哔哩哔哩”分组，再用动态“移除策略组”对某个订阅隐藏额外的地区组。

## 3. 静态编排：策略组删除

规则编辑器的「规则内容 → 策略组」每个组都有删除入口。删除前会计算影响并让用户选择引用规则的处理方式：

| 策略 | 行为 |
| --- | --- |
| 保留分流（默认） | 引用该组的规则改为原组首个可引用成员；找不到时用 `DIRECT` |
| 改为 DIRECT | 引用该组的规则目标统一改为 `DIRECT` |
| 一并删除规则 | 删除引用该组的普通规则；`FINAL` / `MATCH` 仍保留并回退 |

清理范围：

- 从 `spec.groups` 删除组定义；
- 从其他 `select` 组的 `members` 与 `raw` 中移除 `[]组名`；
- 更新规则条目的 `target`；
- 保留其他组、规则顺序与来源选项不变；
- 保存 / 发布后 `/__sg/rules/<id>.ini` 不再输出该组。

## 4. 动态编排：移除策略组

「动态能力 → 移除策略组」每行填写一个组名，支持 `*` 通配符。网关在 Clash / Mihomo 输出阶段：

1. 移除匹配的策略组定义；
2. 从其他组的 `proxies` 成员中移除这些组名；
3. 将 `rules` 中指向这些组的目标准确替换为原组首个非移除成员，找不到时用 `DIRECT`；
4. 保留静态规则内容不变，输出仍带原有规则顺序与其他组。

该能力只对 Clash / Mihomo 输出生效；Surge、Quantumult 等其他目标继续使用静态规则内容。

## 5. 设计原则

- **基于其他规则**：允许内置、远程或手写规则作为基座，编排只做增量变换。
- **静态与动态分离**：永久裁剪用静态删除；按订阅 / 场景临时裁剪用动态移除。
- **可预期**：删除前展示影响与回退目标；动态移除不静默改写静态规则。
- **简单优先**：分组名、通配符、每行一项，不要求用户编写脚本或表达式。
- **安全边界**：不引入任意脚本执行；所有变换只作用于结构化规则字段与 Clash YAML。

## 6. 后续方向

- 分组重命名、批量选择与成员编辑；
- 规则目标批量映射（例如把某个地区的所有规则改到新组）；
- 规则过滤（按域名 / 规则类型 / 目标组删除或追加）；
- 输出 `rule-providers` / `sub-rules` 的编排模式；
- 将静态与动态操作保存为可复用的“编排方案”。

## 7. 限制

- 动态移除策略组仅支持 Clash / Mihomo；其他目标只能使用静态删除。
- 静态删除会修改规则内容，保存前可通过预览与校验确认；删除后需要重新保存 / 发布规则。
- 组内引用使用 `[]组名` 形式；正则节点筛选不属于组引用，不会被误删。
