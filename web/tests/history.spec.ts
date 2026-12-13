import { expect } from "@playwright/test";
import { logIn } from "./login.ts";
import { test } from "./server.ts";

test("returns to an earlier version", async ({ page, server }) => {
  await logIn(page, server);
  await page.goto(`${server.url}#site/front`);
  await page.getByLabel("Host names").fill("localhost other.example");
  await page.getByRole("button", { name: "Check and compare" }).click();
  await page.getByLabel("Comment").fill("one more name");
  await page.getByRole("button", { name: "Activate" }).click();
  await expect(page.getByRole("heading", { name: "Sites" })).toBeVisible();

  await page.getByRole("link", { name: "History" }).click();
  const rows = page.getByRole("row");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(1)).toContainText("kim");
  await expect(rows.nth(1)).toContainText("one more name");
  await expect(rows.nth(2)).toContainText("change in the file");

  await rows.nth(2).getByRole("link").click();
  const comparison = page.getByRole("region", { name: "Changes" });
  await expect(comparison).toContainText('- hosts = ["localhost", "other.example"]');
  await page.getByRole("button", { name: "Activate" }).click();
  await expect(rows).toHaveCount(4);

  await rows.nth(1).getByRole("link").click();
  await expect(comparison).toContainText("Nothing changes.");
  await expect(page.getByRole("button", { name: "Activate" })).toBeHidden();
});

test("shows certificates that expire soon", async ({ page, server }) => {
  await logIn(page, server);
  await page.getByRole("alert").getByRole("link", { name: "old" }).click();
  const card = page.getByRole("listitem").filter({ hasText: "secure.example" });
  await expect(card).toContainText("expires soon");
  await expect(card).toContainText("from files");
});
