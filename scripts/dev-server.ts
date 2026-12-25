// 开发模式启动 Rust 后端：默认把 /admin 跳转到本机 Vite（27102），让页面走 Vite 热更新。
// 如确实想在后端直接看内嵌静态构建，可显式设置 DEV_FRONTEND_URL= 为空。
import { startBackendSupervisor } from "./dev-backend.ts";
const env: Record<string, string | undefined> = { ...process.env };
if (env.DEV_FRONTEND_URL === undefined) {
  env.DEV_FRONTEND_URL = "http://127.0.0.1:27102";
}
if (env.DEV_PUBLIC_URL === undefined) {
  env.DEV_PUBLIC_URL = "http://127.0.0.1:27103";
}
// 本机开发默认让管理端口监听所有 IPv4 接口，局域网设备也能访问；
// 需要仅本机回环访问时显式设置 ADMIN_HOST=127.0.0.1。
if (env.ADMIN_HOST === undefined) {
  env.ADMIN_HOST = "0.0.0.0";
}
console.log(
  env.DEV_FRONTEND_URL
    ? `[dev] Rust backend will redirect /admin to Vite: ${env.DEV_FRONTEND_URL}`
    : "[dev] DEV_FRONTEND_URL is empty; serving embedded dist/web (no hot reload)",
);
console.log(
  env.DEV_PUBLIC_URL
    ? `[dev] Rust backend will proxy the public page to Vite: ${env.DEV_PUBLIC_URL}/ui/`
    : "[dev] DEV_PUBLIC_URL is empty; serving embedded dist/public (no hot reload)",
);
if (env.ADMIN_HOST === "0.0.0.0") {
  console.log(
    "[dev] admin listens on 0.0.0.0 (LAN accessible); set ADMIN_HOST=127.0.0.1 to restrict to loopback",
  );
}
const backend = startBackendSupervisor({ env });
let closing = false;
async function shutdown(code: number) {
  if (closing) return;
  closing = true;
  await backend.stop();
  process.exit(code);
}
process.on("SIGINT", () => {
  void shutdown(0);
});
process.on("SIGTERM", () => {
  void shutdown(0);
});
const code = await backend.exited;
await shutdown(code);
