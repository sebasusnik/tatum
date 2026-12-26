// What the page cannot do by itself, done by the dev server on this machine:
// keep a rig as a file, and list the ones kept. Local only: another site's
// page is refused.

import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import type { IncomingMessage, ServerResponse } from "node:http";
import { join, resolve } from "node:path";
import type { Plugin } from "vite";

const NOMBRE = /^[a-z0-9_-]{1,60}$/;

function cuerpo(req: IncomingMessage): Promise<unknown> {
  return new Promise((bien, mal) => {
    let t = "";
    req.setEncoding("utf8");
    req.on("data", (d: string) => {
      t += d;
      if (t.length > 1_000_000) {
        mal(new Error("demasiado largo"));
        req.destroy();
      }
    });
    req.on("end", () => {
      try {
        bien(JSON.parse(t));
      } catch (e) {
        mal(e);
      }
    });
    req.on("error", mal);
  });
}

export function designer(carpeta: string): Plugin {
  const dir = resolve(carpeta);
  const guardados = () =>
    existsSync(dir)
      ? readdirSync(dir)
          .filter((f) => f.endsWith(".synth"))
          .map((f) => f.slice(0, -6))
          .filter((f) => NOMBRE.test(f))
          .sort()
          .reverse()
      : [];

  const atender = async (req: IncomingMessage, res: ServerResponse, siguiente: () => void) => {
    if (!req.url?.startsWith("/api/")) return siguiente();
    const contestar = (codigo: number, x: unknown) => {
      res.statusCode = codigo;
      res.setHeader("content-type", "application/json; charset=utf-8");
      res.end(JSON.stringify(x));
    };
    // A page of another site can reach this port; it cannot say it is ours.
    const host = req.headers.host ?? "";
    const origen = req.headers.origin;
    const local = /^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?$/.test(host);
    if (!local || (origen !== undefined && origen !== `http://${host}`)) return contestar(403, { error: "no" });
    try {
      const url = new URL(req.url, "http://localhost");
      if (req.method === "GET" && url.pathname === "/api/guardados") return contestar(200, { guardados: guardados() });
      if (req.method === "GET" && url.pathname === "/api/abrir") {
        const n = url.searchParams.get("nombre") ?? "";
        if (!guardados().includes(n)) return contestar(404, { error: "No está ese guardado." });
        return contestar(200, { texto: readFileSync(join(dir, `${n}.synth`), "utf8") });
      }
      if (req.method !== "POST" || !/^application\/json/.test(req.headers["content-type"] ?? ""))
        return contestar(405, { error: "no" });
      const x = (await cuerpo(req)) as Record<string, unknown>;
      if (url.pathname === "/api/guardar") {
        const base = String(x.nombre ?? "")
          .toLowerCase()
          .normalize("NFD")
          .replace(/[^a-z0-9]+/g, "_")
          .replace(/^_+|_+$/g, "")
          .slice(0, 40);
        if (!base || typeof x.texto !== "string") return contestar(400, { error: "Falta el nombre." });
        mkdirSync(dir, { recursive: true });
        // Never over another: the next number, and `wx` refuses a race.
        for (let i = 1; i < 1000; i++) {
          const nombre = `${base}_${String(i).padStart(2, "0")}`;
          if (existsSync(join(dir, `${nombre}.synth`))) continue;
          writeFileSync(join(dir, `${nombre}.synth`), x.texto, { flag: "wx" });
          return contestar(200, { nombre, archivo: join(dir, `${nombre}.synth`), guardados: guardados() });
        }
        return contestar(409, { error: "Hay demasiados con ese nombre." });
      }
      return contestar(404, { error: "no" });
    } catch (e) {
      return contestar(500, { error: e instanceof Error ? e.message : String(e) });
    }
  };
  return {
    name: "tatum-designer",
    configureServer(s) {
      s.middlewares.use((req, res, next) => void atender(req, res, next).catch(next));
    },
  };
}
