import { defineConfig, loadEnv } from "vite";
import solid from "vite-plugin-solid";
import { designer } from "./servidor.ts";

export default defineConfig(({ mode }) => {
  // Where the designer keeps its rigs: `TATUM_GUARDADOS` in `.env.local`.
  const env = loadEnv(mode, import.meta.dirname, "TATUM_");
  return {
    plugins: [solid(), designer(env.TATUM_GUARDADOS || "local/guardados", env.TATUM_CANCIONES || "local/canciones")],
    worker: { format: "es" },
    build: {
      rollupOptions: { input: ["index.html", "designer.html", "estudio.html"] },
    },
    server: {
      // The library is read from ../compose at dev time.
      fs: { allow: [".."] },
    },
  };
});
