import path from "node:path";
import vue from "@vitejs/plugin-vue";
import { defineConfig, type Plugin } from "vite";

const publicRoot = path.resolve(import.meta.dirname, "src/public");
const publicBackendOrigin = "http://127.0.0.1:27100";

// 开发时直接访问公开页 Vite（27103）也必须遵守「公开页」开关，
// 避免绕过 Rust 公网入口总闸继续看到公开页。
function publicServiceGatePlugin(): Plugin {
  return {
    name: "subgate-public-service-gate",
    apply: "serve",
    configureServer(server) {
      let checkedAt = 0;
      let allowed = true;
      let pending: Promise<boolean> | null = null;
      function publicPageAllowed(): Promise<boolean> {
        const now = Date.now();
        if (now - checkedAt < 1000) return Promise.resolve(allowed);
        if (pending) return pending;
        pending = fetch(`${publicBackendOrigin}/api/public/config`, {
          headers: { accept: "application/json" },
        })
          .then(async (gate) => {
            await gate.text().catch(() => "");
            allowed = gate.status !== 404;
            checkedAt = Date.now();
            return allowed;
          })
          .catch(() => true)
          .finally(() => {
            pending = null;
          });
        return pending;
      }
      server.middlewares.use((req, res, next) => {
        const method = req.method ?? "GET";
        if (method !== "GET" && method !== "HEAD") {
          next();
          return;
        }
        const pathname = (req.url ?? "/").split("?")[0] ?? "/";
        const isPublicAsset = pathname === "/" || pathname === "/ui" || pathname.startsWith("/ui/");
        if (!isPublicAsset) {
          next();
          return;
        }
        void publicPageAllowed().then((ok) => {
          if (ok) {
            next();
            return;
          }
          res.statusCode = 404;
          res.setHeader("content-type", "text/plain; charset=utf-8");
          res.setHeader("cache-control", "no-store");
          res.end("Not Found");
        });
      });
    },
  };
}

export default defineConfig({
  root: publicRoot,
  base: "/ui/",
  // 与管理后台 Vite 分开依赖预构建缓存，避免两个开发服务器互相覆盖 node_modules/.vite。
  cacheDir: path.resolve(import.meta.dirname, "node_modules/.vite-public"),
  plugins: [vue(), publicServiceGatePlugin()],
  resolve: {
    alias: {
      "@shared": path.resolve(import.meta.dirname, "src/shared"),
      "@web": path.resolve(import.meta.dirname, "src/web"),
    },
  },
  build: {
    outDir: path.resolve(import.meta.dirname, "dist/public"),
    emptyOutDir: true,
    target: "es2022",
    rollupOptions: {
      input: path.resolve(publicRoot, "index.html"),
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return undefined;
          // Markdown 渲染器只在确有公告时按需加载，不能并入首屏 vendor。
          if (/[\\/](markdown-it|linkify-it|mdurl|uc\.micro|entities|punycode(?:\.js)?)[\\/]/.test(id)) {
            return undefined;
          }
          if (id.includes("lucide-vue-next")) return "icons";
          if (/[\\/](@vue|vue)[\\/]/.test(id)) return "vue";
          return "vendor";
        },
      },
    },
  },
  server: {
    // 监听所有 IPv4 接口，方便局域网设备调试公开页热更新（本机用 127.0.0.1:27103）。
    host: "0.0.0.0",
    port: 27103,
    strictPort: true,
    hmr: {
      // 开发时公开页由后端 27100 反向代理，浏览器直接连接 27103 的 HMR WebSocket。
      clientPort: 27103,
    },
    fs: {
      allow: [path.resolve(import.meta.dirname)],
    },
    watch: {
      ignored: ["**/target/**", "**/dist/**", "**/data/**"],
    },
    proxy: {
      "/api/public": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/sub": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/d": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
    },
  },
});
