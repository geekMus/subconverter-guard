const NON_TEXT_INPUT_TYPES = new Set([
  "checkbox",
  "radio",
  "file",
  "range",
  "color",
  "hidden",
  "button",
  "submit",
  "reset",
  "image",
]);

/**
 * 单行输入框在移动端浏览器失焦后可能保留横向滚动位置，
 * 导致未聚焦时展示值的中段而非开头；失焦后将 scrollLeft 复位。
 */
export function installInputBlurScrollReset(): void {
  if (typeof document === "undefined") return;
  document.addEventListener(
    "focusout",
    (event) => {
      const target = event.target;
      if (!(target instanceof HTMLInputElement)) return;
      if (target.type && NON_TEXT_INPUT_TYPES.has(target.type)) return;
      requestAnimationFrame(() => {
        if (document.activeElement !== target) target.scrollLeft = 0;
      });
    },
    true,
  );
}
