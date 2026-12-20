/**
 * 让表格纵向滚动条只出现在内容区域：
 * 表头 sticky 仍留在滚动容器内，但外层卡片用伪元素遮住表头高度范围内的滚动条。
 * 变量由 ResizeObserver 在表格挂载、尺寸变化或数据刷新后同步。
 */
export function initTableScrollMask(): () => void {
  let disposed = false;
  let frame = 0;
  const observed = new WeakSet<Element>();
  const resizeObserver =
    typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => schedule()) : null;

  function sync() {
    if (disposed) return;
    document.querySelectorAll<HTMLElement>(".st-table-scroll").forEach((scroller) => {
      const host = scroller.closest<HTMLElement>(".st-table-card, .st-table-frame");
      if (!host) return;
      const thead = scroller.querySelector<HTMLElement>("thead");
      const headHeight = thead ? Math.ceil(thead.getBoundingClientRect().height) : 0;
      const scrollbarWidth = Math.max(0, scroller.offsetWidth - scroller.clientWidth);
      host.style.setProperty("--st-table-head-h", `${headHeight}px`);
      host.style.setProperty("--st-table-scrollbar-w", `${scrollbarWidth}px`);
      if (resizeObserver) {
        if (!observed.has(scroller)) {
          observed.add(scroller);
          resizeObserver.observe(scroller);
        }
        if (thead && !observed.has(thead)) {
          observed.add(thead);
          resizeObserver.observe(thead);
        }
      }
    });
  }

  function schedule() {
    if (disposed || frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      sync();
    });
  }

  const mutationObserver =
    typeof MutationObserver !== "undefined" ? new MutationObserver(() => schedule()) : null;
  if (document.body) {
    mutationObserver?.observe(document.body, { childList: true, subtree: true });
  }
  window.addEventListener("resize", schedule);
  void document.fonts?.ready?.then(() => schedule()).catch(() => {});
  schedule();

  return () => {
    disposed = true;
    if (frame) cancelAnimationFrame(frame);
    resizeObserver?.disconnect();
    mutationObserver?.disconnect();
    window.removeEventListener("resize", schedule);
  };
}
