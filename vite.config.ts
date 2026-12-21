import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

export default defineConfig({
  base: "/admin/",
  plugins: [vue(), tailwindcss()],
  resolve: {
    alias: {
      "@shared": path.resolve(import.meta.dirname, "src/shared"),
      "@web": path.resolve(import.meta.dirname, "src/web"),
    },
  },
  build: {
    outDir: "dist/web",
    emptyOutDir: true,
    target: "es2022",
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("element-plus") || id.includes("@element-plus")) return "element-plus";
          if (id.includes("lucide-vue-next")) return "icons";
          if (/[\\/](@vue|vue)[\\/]/.test(id)) return "vue";
          return "vendor";
        },
      },
    },
  },
  server: {
    // 固定监听 IPv4 回环，与 DEV_FRONTEND_URL 默认值 http://127.0.0.1:27102 保持一致；
    // 否则 Windows 上 Vite 可能只绑定 ::1，导致后端 302 跳转后无法打开页面。
    host: "127.0.0.1",
    port: 27102,
    strictPort: true,
    watch: {
      ignored: ["**/target/**", "**/dist/**", "**/data/**"],
    },
    proxy: {
      // Admin API + metrics live on the internal admin listener.
      "/api": {
        target: "http://127.0.0.1:27101",
        changeOrigin: true,
      },
      "/metrics": {
        target: "http://127.0.0.1:27101",
        changeOrigin: true,
      },
      // Original subconverter public endpoints live on the public listener.
      "/sub": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/sub2clashr": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/surge2clash": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/getprofile": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/getruleset": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/render": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/convert": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/version": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/qx-rewrite": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
      "/qx-script": {
        target: "http://127.0.0.1:27100",
        changeOrigin: true,
      },
    },
  },
});
