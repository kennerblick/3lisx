import { expect } from "@playwright/test";
import { readFileSync } from "node:fs";
import { logIn } from "./login.ts";
import { test } from "./server.ts";

test("operators prepare a change but cannot activate it", async ({ page, server }) => {
  const password = server.addUser("lou", "operator");
  await logIn(page, { ...server, password }, "lou");
  await page.getByRole("link", { name: "Sites" }).click();
  await page.getByRole("link", { name: "Change: front" }).click();
  await page.getByLabel("Host names").fill("localhost other.example");
  await page.getByRole("button", { name: "Check and compare" }).click();
  await expect(page.getByText(/Only administrators can activate/)).toBeVisible();
  await expect(page.getByText(/Files and certificates were not checked/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Activate" })).toBeHidden();

  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Save configuration" }).click();
  const file = await (await download).path();
  expect(readFileSync(file, "utf8")).toContain('hosts = ["localhost", "other.example"]');
});

test("readers only look", async ({ page, server }) => {
  const password = server.addUser("lou", "read-only");
  await logIn(page, { ...server, password }, "lou");
  await page.getByRole("link", { name: "Sites" }).click();
  await expect(page.getByRole("heading", { name: "localhost" })).toBeVisible();
  await expect(page.getByRole("link", { name: "New site" })).toBeHidden();
  await expect(page.getByRole("link", { name: /^Change: / })).toBeHidden();
});
