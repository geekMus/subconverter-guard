export interface DataTableColumn<T = Record<string, unknown>> {
  key: string;
  label: string;
  align?: "left" | "center" | "right";
  fixed?: "left" | "right";
  /** 默认隐藏，可在「筛选字段」中勾选显示 */
  defaultHidden?: boolean;
  width?: string | number;
  minWidth?: string | number;
  maxWidth?: number;
  grow?: number;
  tabletWidth?: string | number;
  tabletMinWidth?: string | number;
  mobileWidth?: string | number;
  mobileMinWidth?: string | number;
  thClass?: string;
  tdClass?: string;
  format?: (row: T) => string;
}
