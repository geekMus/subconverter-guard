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
      // md-editor-v3 引入的代码块语言包与公告场景无关，替换为空集合以缩小嵌入式产物。
      "@codemirror/language-data": path.resolve(
        import.meta.dirname,
        "src/web/codemirrorLanguageDataStub.ts",
      ),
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
          // 编辑器与日期组件只在对应页面/弹窗按需加载，保持首屏 vendor 精简。
          if (
            /[\\/](md-editor-v3|codemirror|@codemirror|@lezer|@vavt|xss|markdown-it|linkify-it|mdurl|uc\.micro|entities|punycode(?:\.js)?|reka-ui|@internationalized|@lucide|medium-zoom|json5)[\\/]/.test(
              id,
            )
          ) {
            return undefined;
          }
          if (id.includes("element-plus") || id.includes("@element-plus")) return "element-plus";
          if (id.includes("lucide-vue-next")) return "icons";
          if (/[\\/](@vue|vue)[\\/]/.test(id)) return "vue";
          return "vendor";
        },
      },
    },
  },
  server: {
    // 监听所有 IPv4 接口：本机可用 127.0.0.1:27102，局域网设备可用本机局域网 IP 访问；
    // 显式使用 0.0.0.0，避免 Windows 上 Vite 只绑定 ::1 导致 127.0.0.1 无法连接。
    host: "0.0.0.0",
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
