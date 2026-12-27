import type { Nota } from "./notas.ts";

/**
 * How many steps go by before the notes say the same again: the smallest
 * turn that nearly all of the pattern repeats. Null when there is none.
 */
export function figuraDe(ns: Nota[], largo: number): number | null {
  const que = new Map(ns.map((n) => [n.paso, n.midis.join() || "x"]));
  if (que.size < 2) return null;
  for (let p = 2; p <= Math.min(32, largo / 2); p++) {
    let igual = 0;
    let total = 0;
    for (let s = p; s < largo; s++) {
      const [a, b] = [que.get(s), que.get(s - p)];
      if (a === undefined && b === undefined) continue;
      total++;
      if (a === b) igual++;
    }
    if (total > 0 && igual / total >= 0.88) return p;
  }
  return null;
}
