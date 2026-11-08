import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import path from "node:path";

// 生产版必须由本地资源加载（WebView2 内 file:// 或自定义协议），不允许依赖 dev server
export default defineConfig({
  plugins: [react()],
  base: "./",
  build: { outDir: "dist", target: "chrome110" },
  resolve: { alias: { "@": path.resolve(__dirname, "src") } },
});
