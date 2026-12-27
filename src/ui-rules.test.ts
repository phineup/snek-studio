// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

// The interface uses only UI SDK and shadcn/ui: no native controls or browser dialogs outside
// src/components/ui.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

const FORBIDDEN = /<(button|input|select|textarea|table|progress|dialog|details|label|fieldset)[\s>]|window\.(confirm|alert|prompt)|@radix-ui|@base-ui/;

it("uses UI SDK and shadcn/ui components only", () => {
  const files = readdirSync("src", { recursive: true, encoding: "utf8" }).filter(
    (f) => f.endsWith(".tsx") && !f.endsWith(".test.tsx") && !f.startsWith(join("components", "ui")),
  );
  expect(files.length).toBeGreaterThan(8);
  for (const f of files) expect(readFileSync(join("src", f), "utf8").match(FORBIDDEN)?.[0], f).toBeUndefined();
});
