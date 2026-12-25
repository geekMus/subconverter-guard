import { computed, onBeforeUnmount, ref } from "vue";
import { useDragAutoScroll } from "./useDragAutoScroll";

export interface SortableDragOptions {
  /** Scroll container element that holds the sortable items */
  getContainer: () => HTMLElement | null;
  /** Resolve item DOM element by its original data index */
  getItemElement: (origIndex: number) => HTMLElement | null;
  /** Current total number of sortable items */
  getItemCount: () => number;
  /** Called once when the user releases at a new index */
  onCommit: (fromIndex: number, toIndex: number) => void;
  /** Edge auto-scroll trigger size (px) */
  edgePx?: number;
  /** Edge auto-scroll max speed (px/frame) */
  maxSpeedPx?: number;
}

/**
 * Reorder a list purely for visual live-preview while dragging.
 */
export function moveItemForPreview<T>(list: T[], from: number | null, to: number | null): T[] {
  if (from === null || to === null || from === to) return list;
  if (from < 0 || from >= list.length || to < 0 || to >= list.length) return list;
  const copy = list.slice();
  const [item] = copy.splice(from, 1);
  if (item === undefined) return list;
  copy.splice(to, 0, item);
  return copy;
}

function syncFormValues(source: HTMLElement, clone: HTMLElement) {
  const srcInputs = source.querySelectorAll("input, textarea, select");
  const clnInputs = clone.querySelectorAll("input, textarea, select");
  const count = Math.min(srcInputs.length, clnInputs.length);
  for (let i = 0; i < count; i += 1) {
    const src = srcInputs[i];
    const cln = clnInputs[i];
    if (src instanceof HTMLInputElement && cln instanceof HTMLInputElement) {
      cln.value = src.value;
      cln.checked = src.checked;
    } else if (src instanceof HTMLTextAreaElement && cln instanceof HTMLTextAreaElement) {
      cln.value = src.value;
    } else if (src instanceof HTMLSelectElement && cln instanceof HTMLSelectElement) {
      cln.value = src.value;
    }
  }
}

export function useSortableDrag(options: SortableDragOptions) {
  const dragFrom = ref<number | null>(null);
  const dragTo = ref<number | null>(null);
  const isDragging = computed(() => dragFrom.value !== null);

  let floatingEl: HTMLElement | null = null;
  let grabOffsetX = 0;
  let grabOffsetY = 0;
  let activePointerId: number | null = null;
  let lastClientX = 0;
  let lastClientY = 0;
  let prevUserSelect = "";
  let prevCursor = "";

  // Remember the last swap direction/clientY so live-reordered items don't
  // flicker back and forth across a shared midpoint.
  let lastSwapY = 0;
  let swapCooldownUntil = 0;

  function normalizeWheelDelta(event: WheelEvent): number {
    if (event.deltaMode === 1) return event.deltaY * 16;
    if (event.deltaMode === 2) return event.deltaY * (window.innerHeight || 800);
    return event.deltaY;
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

  function scrollByDelta(delta: number): boolean {
    if (!delta) return false;
    const container = options.getContainer();
    if (container && isVerticallyScrollable(container)) {
      const before = container.scrollTop;
      container.scrollTop = before + delta;
      if (Math.abs(container.scrollTop - before) > 0.5) return true;
    }
    const ancestor = findScrollableAncestor(container);
    if (ancestor) {
      const before = ancestor.scrollTop;
      ancestor.scrollTop = before + delta;
      if (Math.abs(ancestor.scrollTop - before) > 0.5) return true;
    }
    const winBefore = window.scrollY;
    window.scrollBy(0, delta);
    return Math.abs(window.scrollY - winBefore) > 0.5;
  }

  function isMultiColumnLayout(order: number[]): boolean {
    let prevRect: DOMRect | null = null;
    for (const origIdx of order) {
      const el = options.getItemElement(origIdx);
      if (!el) continue;
      const rect = el.getBoundingClientRect();
      if (prevRect && Math.abs(prevRect.top - rect.top) < Math.min(prevRect.height, rect.height) * 0.5) {
        return true;
      }
      prevRect = rect;
    }
    return false;
  }

  function updateHoverIndex(clientX: number, clientY: number) {
    const from = dragFrom.value;
    const to = dragTo.value;
    const count = options.getItemCount();
    if (from === null || to === null || count <= 1) return;

    const now = performance.now();
    if (now < swapCooldownUntil) return;

    // Inspect the dragged ghost's current neighbors in display order by building
    // the virtual order of original indices.
    const order = moveItemForPreview(
      Array.from({ length: count }, (_, i) => i),
      from,
      to,
    );

    const currentPos = order.indexOf(from);
    if (currentPos < 0) return;

    if (isMultiColumnLayout(order)) {
      for (let pos = 0; pos < order.length; pos += 1) {
        const origIdx = order[pos];
        if (origIdx === undefined || origIdx === from) continue;
        const el = options.getItemElement(origIdx);
        if (!el) continue;
        const rect = el.getBoundingClientRect();
        if (
          clientX >= rect.left &&
          clientX <= rect.right &&
          clientY >= rect.top &&
          clientY <= rect.bottom
        ) {
          if (pos !== currentPos) {
            dragTo.value = pos;
            lastSwapY = clientY;
            swapCooldownUntil = now + 70;
          }
          break;
        }
      }
      return;
    }

    const movedDown = clientY >= lastSwapY;

    if (movedDown && currentPos < order.length - 1) {
      const nextOrigIdx = order[currentPos + 1];
      const nextEl = nextOrigIdx !== undefined ? options.getItemElement(nextOrigIdx) : null;
      if (nextEl) {
        const rect = nextEl.getBoundingClientRect();
        if (clientY > rect.top + rect.height * 0.45) {
          dragTo.value = currentPos + 1;
          lastSwapY = clientY;
          swapCooldownUntil = now + 55;
        }
      }
    } else if (!movedDown && currentPos > 0) {
      const prevOrigIdx = order[currentPos - 1];
      const prevEl = prevOrigIdx !== undefined ? options.getItemElement(prevOrigIdx) : null;
      if (prevEl) {
        const rect = prevEl.getBoundingClientRect();
        if (clientY < rect.top + rect.height * 0.55) {
          dragTo.value = currentPos - 1;
          lastSwapY = clientY;
          swapCooldownUntil = now + 55;
        }
      }
    }

    // Also allow jumping multiple items rapidly (e.g., fast drag or after edge scroll)
    if (Math.abs(clientY - lastSwapY) > 120) {
      for (let pos = 0; pos < order.length; pos += 1) {
        const origIdx = order[pos];
        if (origIdx === undefined || origIdx === from) continue;
        const el = options.getItemElement(origIdx);
        if (!el) continue;
        const rect = el.getBoundingClientRect();
        if (clientY >= rect.top && clientY <= rect.bottom) {
          if (pos !== currentPos) {
            dragTo.value = pos;
            lastSwapY = clientY;
            swapCooldownUntil = now + 55;
          }
          break;
        }
      }
    }
  }

  const autoScroll = useDragAutoScroll({
    getContainer: options.getContainer,
    onScrollTick: (clientY) => updateHoverIndex(lastClientX, clientY),
    edgePx: options.edgePx ?? 72,
    maxSpeedPx: options.maxSpeedPx ?? 20,
  });

  function positionFloating(clientX: number, clientY: number) {
    if (!floatingEl) return;
    const x = clientX - grabOffsetX;
    const y = clientY - grabOffsetY;
    floatingEl.style.transform = `translate3d(${Math.round(x)}px, ${Math.round(y)}px, 0) scale(1.015)`;
  }

  function cleanup() {
    autoScroll.stop();
    if (floatingEl) {
      floatingEl.remove();
      floatingEl = null;
    }
    window.removeEventListener("pointermove", onPointerMove);
    window.removeEventListener("pointerup", onPointerUp);
    window.removeEventListener("pointercancel", onPointerCancel);
    window.removeEventListener("wheel", onWheel, true);
    window.removeEventListener("keydown", onKeyDown);
    document.body.style.userSelect = prevUserSelect;
    document.body.style.cursor = prevCursor;
    activePointerId = null;
  }

  function finish(commit: boolean) {
    const from = dragFrom.value;
    const to = dragTo.value;
    cleanup();
    dragFrom.value = null;
    dragTo.value = null;
    if (commit && from !== null && to !== null && from !== to) {
      options.onCommit(from, to);
    }
  }

  function onWheel(event: WheelEvent) {
    if (dragFrom.value === null) return;
    const delta = normalizeWheelDelta(event);
    if (!delta) return;
    const scrolled = scrollByDelta(delta);
    if (scrolled) {
      event.preventDefault();
      // Keep drag ghost updating smoothly against scrolled positions
      swapCooldownUntil = 0;
      lastSwapY = lastClientY - Math.sign(delta) * 16;
      updateHoverIndex(lastClientX, lastClientY);
    }
  }

  function onPointerMove(event: PointerEvent) {
    if (activePointerId !== null && event.pointerId !== activePointerId) return;
    event.preventDefault();
    lastClientX = event.clientX;
    lastClientY = event.clientY;
    positionFloating(event.clientX, event.clientY);
    autoScroll.update(event.clientY);
    updateHoverIndex(event.clientX, event.clientY);
  }

  function onPointerUp(event: PointerEvent) {
    if (activePointerId !== null && event.pointerId !== activePointerId) return;
    finish(true);
  }

  function onPointerCancel(event: PointerEvent) {
    if (activePointerId !== null && event.pointerId !== activePointerId) return;
    finish(false);
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      finish(false);
    }
  }

  function startDrag(index: number, event: PointerEvent) {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    const itemEl = options.getItemElement(index);
    if (!itemEl) return;

    event.preventDefault();
    event.stopPropagation();

    const rect = itemEl.getBoundingClientRect();
    grabOffsetX = event.clientX - rect.left;
    grabOffsetY = event.clientY - rect.top;
    activePointerId = event.pointerId;
    lastClientX = event.clientX;
    lastClientY = event.clientY;
    lastSwapY = event.clientY;
    swapCooldownUntil = 0;

    // Clone the exact real card so the lifted preview looks 100% authentic.
    const computedStyle = window.getComputedStyle(itemEl);
    const clone = itemEl.cloneNode(true) as HTMLElement;
    syncFormValues(itemEl, clone);
    clone.removeAttribute("id");
    clone.removeAttribute("draggable");
    clone.querySelectorAll("[id]").forEach((node) => node.removeAttribute("id"));
    const bg = computedStyle.backgroundColor;
    const isTransparent = !bg || bg === "transparent" || bg === "rgba(0, 0, 0, 0)";
    clone.style.position = "fixed";
    clone.style.top = "0px";
    clone.style.left = "0px";
    clone.style.width = `${rect.width}px`;
    clone.style.height = `${rect.height}px`;
    clone.style.margin = "0";
    clone.style.boxSizing = "border-box";
    clone.style.listStyle = "none";
    clone.style.overflow = "hidden";
    clone.style.zIndex = "9999";
    clone.style.pointerEvents = "none";
    clone.style.willChange = "transform";
    clone.style.opacity = "0.98";
    clone.style.backgroundColor = "var(--st-bg)";
    if (!isTransparent) {
      clone.style.backgroundImage = `linear-gradient(${bg}, ${bg})`;
    }
    clone.style.border = "1px solid var(--st-brand-line)";
    clone.style.borderRadius =
      computedStyle.borderRadius && computedStyle.borderRadius !== "0px"
        ? computedStyle.borderRadius
        : "var(--st-r-lg)";
    clone.style.boxShadow = "var(--st-shadow-3)";
    clone.style.transition = "box-shadow 120ms ease";
    document.body.appendChild(clone);
    floatingEl = clone;

    prevUserSelect = document.body.style.userSelect;
    prevCursor = document.body.style.cursor;
    document.body.style.userSelect = "none";
    document.body.style.cursor = "grabbing";

    dragFrom.value = index;
    dragTo.value = index;
    positionFloating(event.clientX, event.clientY);

    window.addEventListener("pointermove", onPointerMove, { passive: false });
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    window.addEventListener("wheel", onWheel, { passive: false, capture: true });
    window.addEventListener("keydown", onKeyDown);

    autoScroll.start(event.clientY, false);
  }

  onBeforeUnmount(() => {
    cleanup();
  });

  return {
    dragFrom,
    dragTo,
    isDragging,
    startDrag,
    cancel: () => finish(false),
  };
}
