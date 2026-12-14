import { expect } from "@playwright/test";
import { logIn } from "./login.ts";
import { test } from "./server.ts";

test("weaknesses are only looked for on request", async ({ page, server }) => {
  await logIn(page, server);
  await page.getByRole("link", { name: "Sites" }).click();
  await page.getByRole("link", { name: "Security check: secure" }).click();
  const result = page.getByRole("status");
  await expect(result).toBeEmpty();
  await page.getByRole("button", { name: "Start check" }).click();
  await expect(result).toContainText("Asked for: secure.example");
  await expect(result).toContainText("The site cannot be reached by its name.");
});
