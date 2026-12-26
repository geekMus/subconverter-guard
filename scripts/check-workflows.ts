#!/usr/bin/env bun
/**
 * 离线校验 GitHub Actions 工作流：YAML 可解析、并发隔离、action 版本、
 * 触发分支范围、手动入口例外与发布分支保护。
 *
 * 用法：bun run scripts/check-workflows.ts [--list]
 */
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = process.cwd();
const WORKFLOW_DIR = join(ROOT, ".github", "workflows");
const ALLOWED_TRIGGER_BRANCHES = new Set(["main", "dev"]);
const NO_MANUAL_DISPATCH = new Set(["quality-checks.yml", "main-inclusion.yml", "sync-main-to-dev.yml"]);
const CLEANUP_WORKFLOW = "cleanup-obsolete-workflow-runs.yml";
const PUBLISH_WORKFLOW = "publish-image.yml";

/** 允许的最低 action 主版本；新增 action 时必须先确认运行时并登记在这里。 */
const MIN_ACTION_MAJOR: Record<string, number> = {
  "actions/checkout": 7,
  "actions/download-artifact": 8,
  "actions/upload-artifact": 7,
  "docker/build-push-action": 7,
  "docker/login-action": 4,
  "docker/metadata-action": 6,
  "docker/setup-buildx-action": 4,
  "docker/setup-qemu-action": 4,
  "oven-sh/setup-bun": 2,
  "Swatinem/rust-cache": 2,
};

/** 使用分支名而不是 vN 标签的 action（例如 Rust 工具链）。 */
const BRANCH_REF_ACTIONS = new Set(["dtolnay/rust-toolchain"]);

type Workflow = Record<string, any>;

interface Finding {
  file: string;
  message: string;
}

const findings: Finding[] = [];
const actionRefs = new Map<string, Set<string>>();

function fail(file: string, message: string): void {
  findings.push({ file, message });
}

function asRecord(value: unknown): Record<string, any> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, any>)
    : null;
}

function branchList(trigger: Record<string, any>, eventName: string): string[] | null {
  const event = asRecord(trigger[eventName]);
  if (!event || event.branches === undefined) return null;
  if (typeof event.branches === "string") return [event.branches];
  if (Array.isArray(event.branches)) return event.branches.map(String);
  return [];
}

function sameSet(actual: string[], expected: string[]): boolean {
  if (actual.length !== expected.length) return false;
  const set = new Set(actual);
  return expected.every((item) => set.has(item));
}

function splitUses(raw: string): { action: string; ref: string } | null {
  const value = raw.trim().replace(/^['"]|['"]$/g, "");
  if (!value || value.startsWith("./") || value.startsWith("docker://")) return null;
  const at = value.lastIndexOf("@");
  if (at <= 0) return null;
  return { action: value.slice(0, at), ref: value.slice(at + 1) };
}

function majorOf(ref: string): number | null {
  const match = /^v?(\d+)/.exec(ref);
  return match ? Number(match[1]) : null;
}

function checkActions(file: string, text: string): void {
  const lines = text.split("\n");
  lines.forEach((line, index) => {
    const match = /^\s*(?:-\s*)?uses:\s*(.+?)\s*(?:#.*)?$/.exec(line);
    if (!match) return;
    const parsed = splitUses(match[1]);
    if (!parsed) return;
    const { action, ref } = parsed;
    if (!actionRefs.has(action)) actionRefs.set(action, new Set());
    actionRefs.get(action)!.add(ref);

    const minimum = MIN_ACTION_MAJOR[action];
    if (minimum === undefined) {
      if (!BRANCH_REF_ACTIONS.has(action)) {
        fail(file, "第 " + (index + 1) + " 行使用了未登记的 action：" + action + "@" + ref);
      }
      return;
    }
    const major = majorOf(ref);
    if (major === null) return; // commit SHA 固定版本或特殊引用，跳过主版本判断
    if (major < minimum) {
      fail(
        file,
        "第 " + (index + 1) + " 行 action 版本过低：" + action + "@" + ref + "，最低要求 v" + minimum,
      );
    }
  });
}

function checkWorkflow(file: string, text: string): Workflow | null {
  let parsed: unknown;
  try {
    parsed = Bun.YAML.parse(text);
  } catch (error) {
    fail(file, "YAML 解析失败：" + (error instanceof Error ? error.message : String(error)));
    return null;
  }
  const workflow = asRecord(parsed);
  if (!workflow) {
    fail(file, "顶层必须是 YAML 对象");
    return null;
  }

  checkActions(file, text);

  const concurrency = asRecord(workflow.concurrency);
  if (!concurrency) {
    fail(file, "缺少工作流顶级 concurrency 配置");
  } else {
    if (concurrency.group !== "${{ github.workflow }}-${{ github.ref }}") {
      fail(file, "concurrency.group 必须是 ${{ github.workflow }}-${{ github.ref }}");
    }
    if (concurrency["cancel-in-progress"] !== true) {
      fail(file, "concurrency.cancel-in-progress 必须是 true");
    }
  }

  const jobs = asRecord(workflow.jobs);
  if (!jobs || Object.keys(jobs).length === 0) {
    fail(file, "缺少 jobs 定义");
  }

  const trigger = asRecord(workflow.on);
  if (!trigger) {
    fail(file, "缺少 on 触发器配置");
    return workflow;
  }

  const hasDispatch = Object.prototype.hasOwnProperty.call(trigger, "workflow_dispatch");
  if (NO_MANUAL_DISPATCH.has(file)) {
    if (hasDispatch) fail(file, "按规则不得配置 workflow_dispatch");
  } else if (!hasDispatch) {
    fail(file, "必须配置 workflow_dispatch（代码质量检查、主从同步检查与合并后同步除外）");
  }

  for (const eventName of ["push", "pull_request"]) {
    if (!Object.prototype.hasOwnProperty.call(trigger, eventName)) continue;
    const event = asRecord(trigger[eventName]);
    if (!event) {
      fail(file, eventName + " 触发器必须是对象并显式限制分支");
      continue;
    }
    if (event.tags !== undefined) {
      fail(file, eventName + " 不允许使用 tags 触发（自动触发只允许面向 main/dev）");
    }
    const branches = branchList(trigger, eventName);
    if (!branches || branches.length === 0) {
      fail(file, eventName + " 必须显式配置 branches: [main] 或 [main, dev]");
    } else {
      for (const branch of branches) {
        if (!ALLOWED_TRIGGER_BRANCHES.has(branch)) {
          fail(file, eventName + " 触发了不允许的分支：" + branch);
        }
      }
    }
  }

  if (file === "quality-checks.yml") {
    const pushBranches = branchList(trigger, "push") ?? [];
    const prBranches = branchList(trigger, "pull_request") ?? [];
    if (!sameSet(pushBranches, ["dev"])) fail(file, "push 仅允许触发 dev 分支");
    if (!sameSet(prBranches, ["main", "dev"])) fail(file, "pull_request 仅允许目标分支 main / dev");
    if (Object.prototype.hasOwnProperty.call(trigger, "pull_request_target")) {
      fail(file, "不允许使用 pull_request_target");
    }
  }

  if (file === "main-inclusion.yml") {
    const prBranches = branchList(trigger, "pull_request") ?? [];
    if (Object.prototype.hasOwnProperty.call(trigger, "push")) fail(file, "不得响应 push");
    if (!sameSet(prBranches, ["main", "dev"])) fail(file, "pull_request 仅允许目标分支 main / dev");
  }

  if (file === "sync-main-to-dev.yml") {
    const prBranches = branchList(trigger, "pull_request") ?? [];
    const pr = asRecord(trigger.pull_request) ?? {};
    const types: string[] = Array.isArray(pr.types) ? pr.types.map(String) : [];
    if (Object.prototype.hasOwnProperty.call(trigger, "push")) fail(file, "不得响应 push");
    if (!sameSet(prBranches, ["main"])) fail(file, "pull_request 仅允许目标分支 main");
    if (!types.includes("closed")) fail(file, "pull_request 必须监听 closed 事件");
  }

  if (file === CLEANUP_WORKFLOW) {
    if (
      Object.prototype.hasOwnProperty.call(trigger, "push") ||
      Object.prototype.hasOwnProperty.call(trigger, "pull_request")
    ) {
      fail(file, "只允许 schedule 与 workflow_dispatch，不得配置 push / pull_request");
    }
    if (!Object.prototype.hasOwnProperty.call(trigger, "schedule")) {
      fail(file, "缺少 schedule 定时触发");
    }
  }

  if (file === PUBLISH_WORKFLOW) {
    const pushBranches = branchList(trigger, "push") ?? [];
    const push = asRecord(trigger.push) ?? {};
    const paths: string[] = Array.isArray(push.paths) ? push.paths.map(String) : [];
    if (!sameSet(pushBranches, ["main"])) fail(file, "push 仅允许触发 main 分支");
    for (const required of ["server/**", "src/**", "Dockerfile", "Dockerfile.cross", "package.json"]) {
      if (!paths.includes(required)) {
        fail(file, "push.paths 必须包含 " + required + "（main 上构建输入变更应自动发布）");
      }
    }
    if (paths.some((item) => item.startsWith(".github/"))) {
      fail(file, "push.paths 不应包含 .github/**（工作流自身变更不应触发镜像发布）");
    }
    if (!hasDispatch) fail(file, "必须保留 workflow_dispatch 手动入口");
    if (jobs) {
      for (const [jobName, rawJob] of Object.entries(jobs)) {
        const job = asRecord(rawJob);
        const condition = typeof job?.if === "string" ? job.if : "";
        if (!condition.includes("github.ref == 'refs/heads/main'")) {
          fail(file, "job " + jobName + " 缺少明确的 main 分支保护条件");
        }
      }
    }
  }

  return workflow;
}

function main(): void {
  let files: string[];
  try {
    files = readdirSync(WORKFLOW_DIR)
      .filter((name) => name.endsWith(".yml") || name.endsWith(".yaml"))
      .sort();
  } catch {
    console.error("找不到 .github/workflows 目录，请在仓库根目录运行。");
    process.exitCode = 1;
    return;
  }
  if (files.length === 0) {
    console.error(".github/workflows 目录为空。");
    process.exitCode = 1;
    return;
  }

  for (const file of files) {
    const text = readFileSync(join(WORKFLOW_DIR, file), "utf8");
    checkWorkflow(file, text);
  }

  if (process.argv.includes("--list")) {
    const rows = [...actionRefs.entries()].sort(([a], [b]) => a.localeCompare(b));
    for (const [action, refs] of rows) console.log(action + "  →  " + [...refs].join(", "));
  }

  if (findings.length > 0) {
    console.error("✘ 工作流检查未通过：\n");
    for (const finding of findings) {
      console.error("  .github/workflows/" + finding.file + "  " + finding.message);
    }
    console.error("\n处理方式见 AGENTS.md 与 docs/operations.md。");
    process.exitCode = 1;
    return;
  }

  const referenceCount = [...actionRefs.values()].reduce((sum, refs) => sum + refs.size, 0);
  console.log("✔ 工作流检查通过：" + files.length + " 个文件、" + referenceCount + " 处 action 引用，触发范围、并发与发布保护均符合规则。");
}

main();
