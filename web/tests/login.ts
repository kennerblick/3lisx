import { expect, type Page } from "@playwright/test";
import type { Server } from "./server.ts";

export async function logIn(page: Page, { url, password }: Server) {
  await page.goto(url);
  await page.getByLabel("Name").fill("kim");
  await page.getByLabel("Password").fill(password);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Overview" })).toBeVisible();
}
