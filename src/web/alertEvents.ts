import { t } from "@shared/i18n";

export interface AlertEventGroup {
  title: string;
  items: readonly string[];
}

/** 通知页展示的触发事件概览；新增告警事件时同步维护。 */
export function alertEventGroups(): AlertEventGroup[] {
  return [
    {
      title: t("后端"),
      items: [t("后端自动暂停"), t("连接检测失败 / 恢复"), t("恢复接收请求"), t("全部后端不可用")],
    },
    {
      title: t("订阅"),
      items: [t("7 天内到期"), t("已过期"), t("流量 ≥ 80%"), t("流量用尽"), t("节点变化")],
    },
  ];
}
