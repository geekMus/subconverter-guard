import { t } from "@shared/i18n";
import type { ConverterTaskSummary } from "@shared/types";

export function converterTaskActionLabel(action: string): string {
  switch (action) {
    case "install":
      return t("安装转换器");
    case "uninstall":
      return t("卸载转换器");
    case "start":
      return t("启动实例");
    case "stop":
      return t("停止实例");
    case "restart":
      return t("重启实例");
    case "check-update":
      return t("检查更新");
    case "update":
      return t("更新实例");
    case "rollback":
      return t("回滚实例");
    case "configure":
      return t("修改容器配置");
    case "auto-update":
      return t("自动更新扫描");
    default:
      return action;
  }
}

export function isConverterTaskActive(
  task?: Pick<ConverterTaskSummary, "status"> | null,
): boolean {
  return task?.status === "queued" || task?.status === "running";
}

export function converterTaskStatusLabel(status: string): string {
  if (status === "queued") return t("排队中");
  if (status === "running") return t("执行中");
  if (status === "success") return t("已完成");
  if (status === "error") return t("失败");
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
  if (total < 60) return t("{seconds} 秒", { seconds: total });
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  if (minutes < 60) return t("{minutes} 分 {seconds} 秒", { minutes, seconds });
  return t("{hours} 小时 {minutes} 分", {
    hours: Math.floor(minutes / 60),
    minutes: minutes % 60,
  });
}
