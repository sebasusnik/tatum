import { test } from "node:test";
import { cadaPerilla } from "./motor.mjs";

test("vidrio: every knob is heard from end to end, and none overloads", () => cadaPerilla("vidrio"));
