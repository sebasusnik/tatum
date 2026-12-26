import { test } from "node:test";
import { cadaPerilla } from "./motor.mjs";

test("bajo: every knob is heard from end to end, and none overloads", () => cadaPerilla("bajo"));
