export interface AlertEventGroup {
  title: string;
  items: readonly string[];
}

/** 通知页展示的触发事件概览；新增告警事件时同步维护。 */
export const ALERT_EVENT_GROUPS: readonly AlertEventGroup[] = [
  {
    title: "后端",
    items: ["后端自动暂停", "连接检测失败 / 恢复", "恢复接收请求", "全部后端不可用"],
  },
  {
    title: "订阅",
    items: ["7 天内到期", "已过期", "流量 ≥ 80%", "流量用尽", "节点变化"],
  },
];
