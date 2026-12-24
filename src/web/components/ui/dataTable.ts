export interface DataTableColumn<T = Record<string, unknown>> {
  key: string;
  label: string;
  align?: "left" | "center" | "right";
  fixed?: "left" | "right";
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
