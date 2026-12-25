/**
 * Compute an insertion slot index (0..elements.length) for a drag operation
 * without jitter caused by an already-rendered virtual placeholder shifting
 * subsequent cards downward.
 */
export function computeInsertSlot(
  elements: Array<{ index: number; el: HTMLElement | null }>,
  clientY: number,
  currentSlot: number | null,
  placeholderHeight: number,
): number {
  if (!elements.length) return 0;

  let slot = 0;
  for (let i = 0; i < elements.length; i += 1) {
    const item = elements[i];
    if (!item?.el) continue;
    const rect = item.el.getBoundingClientRect();
    // Compensate for the visual shift created by the currently open placeholder
    // above this element so the pointer doesn't oscillate across the boundary.
    const shift =
      currentSlot !== null && currentSlot <= i && placeholderHeight > 0
        ? placeholderHeight
        : 0;
    const mid = rect.top - shift + rect.height / 2;
    if (clientY < mid) {
      return i;
    }
    slot = i + 1;
  }
  return slot;
}

/**
 * Convert an insertion slot (before index `insertSlot`) into the destination
 * index passed to `splice(from, 1)` -> `splice(to, 0, moved)`.
 */
export function slotToMoveIndex(fromIndex: number, insertSlot: number): number {
  if (insertSlot === fromIndex || insertSlot === fromIndex + 1) {
    return fromIndex;
  }
  return insertSlot > fromIndex ? insertSlot - 1 : insertSlot;
}
