import { expect, test } from "@playwright/test";
import { conditionOf } from "../src/certificates.ts";

test("certificates need attention after 90 % of their validity", () => {
  const certificate = {
    name: "site",
    valid_from: "2026-01-01T00:00:00Z",
    expires: "2026-04-11T00:00:00Z",
  };
  const on = (day: string) => conditionOf(certificate, Date.parse(`2026-${day}T00:00:00Z`));
  expect(on("03-31")).toBe("valid");
  expect(on("04-01")).toBe("soon");
  expect(on("04-11")).toBe("expired");
  expect(conditionOf({ name: "site" })).toBe("missing");
});
