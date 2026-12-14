import { expect } from "@playwright/test";
import { logIn } from "./login.ts";
import { test } from "./server.ts";

test("weaknesses are only looked for on request", async ({ page, server }) => {
  await logIn(page, server);
  await page.getByRole("link", { name: "Sites" }).click();
  await page.getByRole("link", { name: "Security check: front" }).click();
  const result = page.getByRole("region", { name: "Result" });
  const start = page.getByRole("button", { name: "Start check" });
  await expect(start).toBeEnabled();
  await expect(result).toBeEmpty();
  await start.click();
  await expect(result).toContainText("Asked for: localhost");
  await expect(result).toContainText("No weaknesses were found.");

  const finding = {
    id: "new",
    severity: "important",
    summary: "Something is wrong.",
    advice: "Repair it.",
    host: "a.example",
    observed: "port 443: refused",
  };
  const report = { checked: ["a.example"], skipped: ["*.example"], findings: [finding] };
  await page.route("**/sites/front/scan", (route) => route.fulfill({ json: report }));
  await start.click();
  for (const text of ["Not asked for: *.example", "Important", "Repair it.", "port 443: refused"]) {
    await expect(result).toContainText(text);
  }
  await expect(result.getByRole("heading")).toHaveText("Something is wrong.");
});
