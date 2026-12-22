import path from "node:path";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

const publicRoot = path.resolve(import.meta.dirname, "src/public");

export default defineConfig({
  root: publicRoot,
  base: "/ui/",
  plugins: [vue()],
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
