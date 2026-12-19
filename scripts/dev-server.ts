// 开发模式启动 Rust 后端：默认把 /admin 跳转到本机 Vite（27102），让页面走 Vite 热更新。
// 如确实想在后端直接看内嵌静态构建，可显式设置 DEV_FRONTEND_URL= 为空。
const env: Record<string, string | undefined> = { ...process.env };
if (env.DEV_FRONTEND_URL === undefined) {
  env.DEV_FRONTEND_URL = "http://127.0.0.1:27102";
}
console.log(
  env.DEV_FRONTEND_URL
    ? `[dev] Rust backend will redirect /admin to Vite: ${env.DEV_FRONTEND_URL}`
    : "[dev] DEV_FRONTEND_URL is empty; serving embedded dist/web (no hot reload)",
);
const child = Bun.spawn(["cargo", "run"], {
  stdio: ["inherit", "inherit", "inherit"],
  env,
});
const forward = () => {
  try {
    child.kill();
  } catch {
    // child already exited
  }
};
process.on("SIGINT", () => {
  forward();
});
process.on("SIGTERM", () => {
  forward();
});
const code = await child.exited;
process.exit(code);
