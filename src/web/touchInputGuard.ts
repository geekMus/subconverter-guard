/**
 * 触屏输入法焦点守卫。
 *
 * 移动端上可筛选 / 允许创建的 Element Plus 选择器（`.el-select` 内部存在可编辑
 * `.el-select__input`）在触摸时会聚焦输入框，导致仅仅想展开选项就弹出软键盘。
 * 这里统一处理（仅 touch / pen 指针，桌面鼠标与键盘保持原生行为）：
 * - 触屏首次点击可筛选选择器（触发器、输入区域或箭头）只展开选项，不聚焦输入框；
 * - 选项列表已经展开后，再次点击输入框才允许聚焦输入（用于过滤或新建选项）；
 * - 菜单展开时点击选择器其他区域则失焦并收起菜单；
 * - 点击下拉选项或清除按钮后，若 Element Plus 为保持键盘操作把焦点移回输入框，立即失焦；
 * - 触屏点击绑定到可筛选选择器输入框的 `label[for]` 时阻止聚焦；
 * - 普通只读选择器（不可筛选 / 不可创建，内部输入框为 readonly）不会弹出软键盘，保持原生行为，
 *   不复用上述拦截以免影响下拉展开。
 * 公开页顶部的自定义选择器（`.pub-select-host`）已有独立守卫，这里主动跳过。
 */
let installed = false;

type TouchTapState =
  | { kind: "allow-input" }
  | { kind: "editable-select"; input: HTMLInputElement; wasOpen: boolean }
  | { kind: "label"; input: HTMLInputElement };

let touchTapState: TouchTapState | null = null;
let touchResetTimer: ReturnType<typeof setTimeout> | null = null;

function isTouchPointer(event: PointerEvent): boolean {
  return event.pointerType === "touch" || event.pointerType === "pen";
}

function clearTouchTapState(): void {
  touchTapState = null;
  if (touchResetTimer !== null) {
    clearTimeout(touchResetTimer);
    touchResetTimer = null;
  }
}

function setTouchTapState(state: TouchTapState): void {
  clearTouchTapState();
  touchTapState = state;
  touchResetTimer = setTimeout(() => {
    touchResetTimer = null;
    touchTapState = null;
  }, 900);
}

function blurActiveSelectInput(): void {
  const active = document.activeElement;
  if (!(active instanceof HTMLElement)) return;
  if (!active.classList.contains("el-select__input")) return;
  active.blur();
}

function selectControlForLabel(label: HTMLLabelElement): HTMLElement | null {
  const id = label.htmlFor;
  if (!id) return null;
  const control = label.ownerDocument.getElementById(id);
  if (!control) return null;
  if (control.classList.contains("el-select__input") || control.closest(".el-select")) {
    return control;
  }
  return null;
}

function editableSelectInput(select: Element): HTMLInputElement | null {
  const input = select.querySelector<HTMLInputElement>(".el-select__input");
  if (!input || input.readOnly || input.disabled) return null;
  return input;
}

function handlePointerDown(event: PointerEvent): void {
  clearTouchTapState();
  if (!isTouchPointer(event)) return;
  const target = event.target instanceof Element ? event.target : null;
  if (!target || target.closest(".pub-select-host")) return;

  // 下拉选项与清除按钮由 Element Plus 在 click 中执行选择 / 清空并调用 focus()，
  // 在该元素自身的 click 监听之后立即失焦（监听器后注册，按注册顺序后执行）。
  const option = target.closest(".el-select-dropdown__item");
  if (option) {
    option.addEventListener(
      "click",
      () => {
        blurActiveSelectInput();
      },
      { once: true },
    );
    return;
  }
  const clearIcon = target.closest(".el-select__clear");
  if (clearIcon) {
    clearIcon.addEventListener(
      "click",
      () => {
        blurActiveSelectInput();
      },
      { once: true },
    );
    return;
  }

  const label = target.closest("label");
  if (label instanceof HTMLLabelElement) {
    const control = selectControlForLabel(label);
    if (control instanceof HTMLInputElement && !control.readOnly) {
      // 聚焦动作发生在 click 阶段，这里先记录，在 click 捕获阶段阻止并把焦点保持在非输入元素。
      blurActiveSelectInput();
      setTouchTapState({ kind: "label", input: control });
    }
    return;
  }

  const select = target.closest(".el-select");
  if (!select) return;
  const input = editableSelectInput(select);
  if (!input) return; // 只读选择器不会弹出输入法，保持原生的打开 / 选择行为
  const onInput = Boolean(target.closest(".el-select__input"));
  const menuOpen = input.getAttribute("aria-expanded") === "true";
  if (onInput && menuOpen) {
    // 选项已展开时再次点击可编辑输入框属于明确的输入意图，允许聚焦与弹出输入法。
    setTouchTapState({ kind: "allow-input" });
    return;
  }
  // 阻止 pointerdown 的默认聚焦行为；随后在 click 捕获阶段接管下拉展开 / 收起。
  event.preventDefault();
  // 若此前有另一个选择器输入框处于聚焦 / 输入状态，先失焦以收起它的菜单与输入法。
  blurActiveSelectInput();
  setTouchTapState({ kind: "editable-select", input, wasOpen: menuOpen });
  if (menuOpen) input.blur();
}

function handleClick(event: MouseEvent): void {
  if (!event.isTrusted) return; // 放行守卫自己触发的程序化 click
  const state = touchTapState;
  if (!state) return;
  touchTapState = null;
  if (touchResetTimer !== null) {
    clearTimeout(touchResetTimer);
    touchResetTimer = null;
  }
  if (state.kind === "allow-input") return;
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return;

  if (state.kind === "label") {
    // 仅阻止 label 把焦点导向可编辑输入框；不主动展开选项，避免紧接着的点击被判定为输入意图。
    event.preventDefault();
    event.stopPropagation();
    return;
  }

  if (target.closest(".el-select__clear") || target.closest(".el-select-dropdown__item")) {
    return;
  }

  if (target.closest(".el-select") === state.input.closest(".el-select")) {
    event.preventDefault();
    event.stopPropagation();
    if (!state.wasOpen) {
      // 程序化 click 不会聚焦输入框，同时沿用 Element Plus 自身的展开逻辑与弹层定位。
      state.input.click();
    }
  }
}

export function installTouchInputGuard(): void {
  if (installed || typeof document === "undefined") return;
  installed = true;
  document.addEventListener("pointerdown", handlePointerDown, true);
  document.addEventListener("click", handleClick, true);
}
