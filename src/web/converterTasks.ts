import type { ConverterTaskSummary } from "@shared/types";

export const CONVERTER_TASK_ACTION_LABELS: Record<string, string> = {
  install: "安装转换器",
  uninstall: "卸载转换器",
  start: "启动实例",
  stop: "停止实例",
  restart: "重启实例",
  "check-update": "检查更新",
  update: "更新实例",
  rollback: "回滚实例",
  configure: "修改容器配置",
  "auto-update": "自动更新扫描",
};

export function converterTaskActionLabel(action: string): string {
  return CONVERTER_TASK_ACTION_LABELS[action] ?? action;
}

export function isConverterTaskActive(
  task?: Pick<ConverterTaskSummary, "status"> | null,
): boolean {
  return task?.status === "queued" || task?.status === "running";
}

export function converterTaskStatusLabel(status: string): string {
  if (status === "queued") return "排队中";
  if (status === "running") return "执行中";
  if (status === "success") return "已完成";
  if (status === "error") return "失败";
  return status;
}

export function converterTaskStatusClass(status: string): string {
  if (status === "queued") return "is-queued";
  if (status === "running") return "is-running";
  if (status === "success") return "is-success";
  if (status === "error") return "is-error";
  return "";
}

export function formatTaskDuration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  if (total < 60) return total + " 秒";
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  if (minutes < 60) return minutes + " 分 " + seconds + " 秒";
  return Math.floor(minutes / 60) + " 小时 " + (minutes % 60) + " 分";
}
