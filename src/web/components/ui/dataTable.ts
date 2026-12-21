export interface DataTableColumn<T = Record<string, unknown>> {
  key: string;
  label: string;
  align?: "left" | "center" | "right";
  width?: string;
  thClass?: string;
  tdClass?: string;
  format?: (row: T) => string;
}
