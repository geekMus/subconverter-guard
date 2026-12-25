import { selectProps } from "element-plus/es/components/select/index";
import { popoverProps } from "element-plus/es/components/popover/index";
import { useTooltipProps } from "element-plus/es/components/tooltip/index";

/** 所有锚定弹出层（下拉、气泡、菜单、日期面板等）与触发元素的统一间距（px）。 */
export const POPUP_OFFSET = 8;

// Element Plus 的 select / tooltip 默认 offset 为 12，popover 未指定时也回落到 tooltip 的 12；
// 分页条数下拉等内部 ElSelect 无法直接传 offset，因此在入口挂载前统一收口默认偏移。
(selectProps.offset as { default?: number }).default = POPUP_OFFSET;
(popoverProps.offset as { default?: number }).default = POPUP_OFFSET;
(useTooltipProps.offset as { default?: number }).default = POPUP_OFFSET;
