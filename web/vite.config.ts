import { defineConfig } from "vite";

/** The names are fixed, because crates/admin/build.rs takes exactly these files. */
export default defineConfig({
  build: {
    emptyOutDir: false,
    cssCodeSplit: false,
    modulePreload: { polyfill: false },
    assetsInlineLimit: 0,
    rolldownOptions: {
      output: {
        entryFileNames: "app.js",
        assetFileNames: "app.[ext]",
        codeSplitting: false,
      },
    },
  },
});
