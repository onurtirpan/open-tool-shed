import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  server: { port: 5173, strictPort: true },
  // Edge WebView2 updates itself, so there are no old browsers to support.
  build: { outDir: "../dist", emptyOutDir: true, target: "es2022" },
});
