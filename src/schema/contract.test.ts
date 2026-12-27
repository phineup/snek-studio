// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// The fake suite's fixtures must match the real event contract.

import Ajv2020 from "ajv/dist/2020";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { eventSchema } from ".";

const ajv = new Ajv2020({ allErrors: true, strict: false });
const validate = ajv.compile(eventSchema);
const dir = join(process.cwd(), "fixtures/events");

describe("fixtures/events", () => {
  const files = readdirSync(dir).filter((f) => f.endsWith(".jsonl"));

  it("has the expected scenarios", () => {
    expect(files.sort()).toEqual(["plan.jsonl", "run-fail.jsonl", "run-ok.jsonl", "validate-invalid.jsonl", "validate.jsonl"]);
  });

  for (const f of files) {
    it(`${f} matches event.schema.json`, () => {
      const lines = readFileSync(join(dir, f), "utf8").split("\n").filter((l) => l.trim());
      for (const [i, line] of lines.entries()) {
        const ok = validate(JSON.parse(line));
        expect(ok, `${f}:${i + 1} ${JSON.stringify(validate.errors?.slice(0, 3))}`).toBe(true);
      }
    });
  }
});
