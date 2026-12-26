const NON_CUSTOM_PROTOCOL_RE = /^(?:https?|mailto|tel|javascript):/i;
const ANY_SCHEME_RE = /^[a-z][a-z0-9+.-]*:/i;

/**
 * 判断链接是否为客户端自定义协议（如 clash://、sing-box://、sub://、surge:///、loon://、quantumult-x:///）。
 */
export function isCustomProtocolUrl(href: string): boolean {
  const trimmed = href.trim();
  return ANY_SCHEME_RE.test(trimmed) && !NON_CUSTOM_PROTOCOL_RE.test(trimmed);
}

/**
 * 监听自定义协议跳转是否成功唤起本地客户端。
 * 若在超时时间内页面未失焦、未隐藏且未卸载，则视为未能唤起并触发降级提示回调。
 * 返回取消函数，用于在组件卸载或切换链接时清理监听与定时器。
 */
export function watchClientImportFallback(
  onFallback: () => void,
  timeoutMs = 1500,
): () => void {
  if (typeof window === "undefined" || typeof document === "undefined") {
    return () => {};
  }

  let settled = false;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const cleanup = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    window.removeEventListener("blur", markLaunched);
    window.removeEventListener("pagehide", markLaunched);
    document.removeEventListener("visibilitychange", onVisibilityChange);
  };

  const markLaunched = () => {
    if (settled) return;
    settled = true;
    cleanup();
  };

  const onVisibilityChange = () => {
    if (document.hidden) markLaunched();
  };

  window.addEventListener("blur", markLaunched);
  window.addEventListener("pagehide", markLaunched);
  document.addEventListener("visibilitychange", onVisibilityChange);

  timer = setTimeout(() => {
    timer = null;
    if (settled) return;
    const stillVisible = !document.hidden;
    const stillFocused =
      typeof document.hasFocus !== "function" || document.hasFocus();
    cleanup();
    settled = true;
    if (stillVisible && stillFocused) {
      onFallback();
    }
  }, timeoutMs);

  return () => {
    if (settled) return;
    settled = true;
    cleanup();
  };
}
