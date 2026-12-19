import { expect, type Page } from "@playwright/test";
import type { Server } from "./server.ts";

type Login = Pick<Server, "url" | "password">;

export async function logIn(page: Page, { url, password }: Login, name = "kim") {
  await page.goto(url);
  await page.getByLabel("Name").fill(name);
  await page.getByLabel("Password").fill(password);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Overview" })).toBeVisible();
}
