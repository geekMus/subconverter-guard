// 一条命令启动管理后台 Vite + 公开页 Vite + Rust 后端，并自动配置热更新。
import { createServer } from "vite";
import { startBackendSupervisor } from "./dev-backend.ts";

const env: Record<string, string | undefined> = { ...process.env };
// Bun 不会在展开 process.env 时保留代理相关变量，这里显式复制，确保后端子进程
// 在需要访问外网（例如拉取公开规则地址）时能继承环境代理。
for (const key of [
  "HTTP_PROXY",
  "HTTPS_PROXY",
  "ALL_PROXY",
  "NO_PROXY",
  "http_proxy",
  "https_proxy",
  "all_proxy",
  "no_proxy",
]) {
  const value = process.env[key];
  if (value !== undefined) env[key] = value;
}
if (env.DEV_FRONTEND_URL === undefined) {
  env.DEV_FRONTEND_URL = "http://127.0.0.1:27102";
}
if (env.DEV_PUBLIC_URL === undefined) {
  env.DEV_PUBLIC_URL = "http://127.0.0.1:27103";
}
// 本机开发默认让服务监听所有 IPv4 接口，局域网设备也能访问；
// 需要仅本机回环访问时显式设置 ADMIN_HOST=127.0.0.1。
if (env.ADMIN_HOST === undefined) {
  env.ADMIN_HOST = "0.0.0.0";
}

const server = await createServer({ configFile: "vite.config.ts" });
await server.listen();
server.printUrls();
const publicServer = await createServer({ configFile: "vite.public.config.ts" });
await publicServer.listen();
publicServer.printUrls();
console.log(
  env.DEV_FRONTEND_URL
    ? `[dev] /admin (27101) -> ${env.DEV_FRONTEND_URL}/admin/ (hot reload enabled)`
    : "[dev] DEV_FRONTEND_URL is empty; serving embedded dist/web (no hot reload)",
);
console.log(
  env.DEV_PUBLIC_URL
    ? `[dev] / (27100) -> ${env.DEV_PUBLIC_URL}/ui/ (hot reload enabled)`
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
  try {
    await publicServer.close();
  } catch {
    // server already closed
  }
  try {
    await server.close();
  } catch {
    // server already closed
  }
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
