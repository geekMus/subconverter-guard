import { onBeforeUnmount } from "vue";

export interface DragAutoScrollOptions {
  /** Primary inner scroll container element */
  getContainer: () => HTMLElement | null;
  /** Called with the latest clientY whenever an auto-scroll step moves the list */
  onScrollTick?: (clientY: number) => void;
  /** Trigger zone in pixels from top/bottom visible edge */
  edgePx?: number;
  /** Maximum scroll delta per animation frame */
  maxSpeedPx?: number;
}

function isVerticallyScrollable(el: HTMLElement): boolean {
  if (el.scrollHeight <= el.clientHeight + 2) return false;
  const style = window.getComputedStyle(el);
  return /(auto|scroll|overlay)/.test(style.overflowY);
}

function findScrollableAncestor(start: HTMLElement | null): HTMLElement | null {
  let node = start?.parentElement ?? null;
  while (node && node !== document.body && node !== document.documentElement) {
    if (isVerticallyScrollable(node)) return node;
    node = node.parentElement;
  }
  return null;
}

function computeEdgeSpeed(
  clientY: number,
  top: number,
  bottom: number,
  edgePx: number,
  maxSpeedPx: number,
): number {
  if (clientY < top + edgePx) {
    const ratio = Math.min(1, Math.max(0.15, (top + edgePx - clientY) / edgePx));
    return -Math.ceil(ratio * maxSpeedPx);
  }
  if (clientY > bottom - edgePx) {
    const ratio = Math.min(1, Math.max(0.15, (clientY - (bottom - edgePx)) / edgePx));
    return Math.ceil(ratio * maxSpeedPx);
  }
  return 0;
}

function tryScrollElement(el: HTMLElement, delta: number): boolean {
  const before = el.scrollTop;
  el.scrollTop = before + delta;
  return Math.abs(el.scrollTop - before) > 0.5;
}

function tryScrollWindow(delta: number): boolean {
  const before = window.scrollY;
  window.scrollBy(0, delta);
  return Math.abs(window.scrollY - before) > 0.5;
}

export function useDragAutoScroll(options: DragAutoScrollOptions) {
  const edgePx = options.edgePx ?? 72;
  const maxSpeedPx = options.maxSpeedPx ?? 20;

  let active = false;
  let lastClientY = 0;
  let rafId: number | null = null;
  let boundDragOver = false;

  function tick() {
    if (!active) {
      rafId = null;
      return;
    }

    const container = options.getContainer();
    const vh = window.innerHeight || document.documentElement.clientHeight;
    let scrolled = false;

    if (container && isVerticallyScrollable(container)) {
      const rect = container.getBoundingClientRect();
      const visTop = Math.max(0, rect.top);
      const visBottom = Math.min(vh, rect.bottom);
      const delta = computeEdgeSpeed(lastClientY, visTop, visBottom, edgePx, maxSpeedPx);
      if (delta !== 0) {
        scrolled = tryScrollElement(container, delta);
      }
    }

    // Fallback to nearest scrollable ancestor (e.g. .st-main) or window when container
    // isn't scrollable (mobile single-column) or has hit its top/bottom edge.
    if (!scrolled) {
      const ancestor = findScrollableAncestor(container);
      if (ancestor) {
        const rect = ancestor.getBoundingClientRect();
        const visTop = Math.max(0, rect.top);
        const visBottom = Math.min(vh, rect.bottom);
        const delta = computeEdgeSpeed(lastClientY, visTop, visBottom, edgePx, maxSpeedPx);
        if (delta !== 0) {
          scrolled = tryScrollElement(ancestor, delta);
        }
      } else {
        const delta = computeEdgeSpeed(lastClientY, 0, vh, edgePx, maxSpeedPx);
        if (delta !== 0) {
          scrolled = tryScrollWindow(delta);
        }
      }
    }

    if (scrolled && options.onScrollTick) {
      options.onScrollTick(lastClientY);
    }

    rafId = window.requestAnimationFrame(tick);
  }

  function onWindowDragOver(event: DragEvent) {
    if (!active) return;
    lastClientY = event.clientY;
  }

  function start(clientY: number, listenHtml5Drag = true) {
    lastClientY = clientY;
    active = true;
    if (listenHtml5Drag && !boundDragOver) {
      window.addEventListener("dragover", onWindowDragOver, true);
      boundDragOver = true;
    }
    if (rafId === null) {
      rafId = window.requestAnimationFrame(tick);
    }
  }

  function update(clientY: number) {
    lastClientY = clientY;
  }

  function stop() {
    active = false;
    if (rafId !== null) {
      window.cancelAnimationFrame(rafId);
      rafId = null;
    }
    if (boundDragOver) {
      window.removeEventListener("dragover", onWindowDragOver, true);
      boundDragOver = false;
    }
  }

  onBeforeUnmount(stop);

  return {
    start,
    update,
    stop,
  };
}
