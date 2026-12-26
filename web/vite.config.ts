import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

export default defineConfig({
  plugins: [solid()],
  build: {
    rollupOptions: { input: ["index.html", "designer.html"] },
  },
  server: {
    // The library is read from ../compose at dev time.
    fs: { allow: [".."] },
  },
});
