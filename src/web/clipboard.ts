export async function copyToClipboard(text: string): Promise<void> {
  if (window.isSecureContext && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // 权限被拒绝或浏览器限制时回退到 execCommand
    }
  }
  const previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const dialogHost = previousFocus?.closest('[role="dialog"], .el-dialog, .el-drawer, dialog');
  const container = dialogHost instanceof HTMLElement ? dialogHost : document.body;

  const textarea = document.createElement("textarea");
  textarea.value = text;
  textarea.setAttribute("readonly", "");
  textarea.setAttribute("aria-hidden", "true");
  textarea.tabIndex = -1;
  textarea.style.position = "fixed";
  textarea.style.top = "0";
  textarea.style.left = "0";
  textarea.style.width = "1px";
  textarea.style.height = "1px";
  textarea.style.padding = "0";
  textarea.style.border = "none";
  textarea.style.outline = "none";
  textarea.style.fontSize = "16px";
  textarea.style.opacity = "0";
  textarea.style.pointerEvents = "none";
  container.appendChild(textarea);
  try {
    textarea.focus({ preventScroll: true });
    textarea.select();
    textarea.setSelectionRange(0, textarea.value.length);
    if (!document.execCommand("copy")) throw new Error("copy failed");
  } finally {
    textarea.blur();
    textarea.remove();
    if (
      previousFocus &&
      previousFocus.isConnected &&
      !previousFocus.matches("input, textarea")
    ) {
      previousFocus.focus({ preventScroll: true });
    }
  }
}
