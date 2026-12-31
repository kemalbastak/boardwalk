import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { viteSingleFile } from "vite-plugin-singlefile";

// A single file: opens in the IDE's sandboxed frame and by double-clicking it in a browser.
export default defineConfig({
  base: "./",
  plugins: [vue(), viteSingleFile()],
  build: { outDir: "../web", emptyOutDir: true },
  test: { environment: "happy-dom" },
});
