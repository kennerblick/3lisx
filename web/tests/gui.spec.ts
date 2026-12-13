import { type Page, expect } from "@playwright/test";
import { type Server, test } from "./server.ts";

async function logIn(page: Page, { url, password }: Server) {
  await page.goto(url);
  await page.getByLabel("Name").fill("kim");
  await page.getByLabel("Password").fill(password);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Overview" })).toBeVisible();
}

test("shows the state after the login until the logout", async ({ page, server }) => {
  await logIn(page, server);
  await expect(page.getByText("kim (operator)")).toBeVisible();
  const configuration = page.getByRole("region", { name: "Active configuration" });
  await expect(configuration).toContainText("<script>alert(1)</script>");

  await page.reload();
  await expect(configuration).toBeVisible();
  await page.getByRole("button", { name: "Log out" }).click();
  await expect(page.getByLabel("Password")).toBeVisible();
  await page.reload();
  await expect(page.getByLabel("Password")).toBeVisible();
});

test("refuses wrong passwords and explains the pause", async ({ page, server }) => {
  await page.goto(server.url);
  await page.getByLabel("Name").fill("kim");
  await page.getByLabel("Password").fill(server.password.slice(1));
  const submit = page.getByRole("button", { name: "Log in" });
  const failure = page.getByRole("alert");
  for (let attempt = 0; attempt < 5; attempt++) {
    const answer = page.waitForResponse("**/session");
    await submit.click();
    expect((await answer).status()).toBe(401);
    await expect(failure).toHaveText("Name or password is wrong.");
    await expect(submit).toBeEnabled();
  }
  await submit.click();
  await expect(failure).toContainText("15 minutes");
});

test("changes the password", async ({ page, server }) => {
  await logIn(page, server);
  await page.getByRole("link", { name: "Change password" }).click();
  const change = async (current: string, password: string, repeated: string) => {
    await page.getByLabel("Current password").fill(current);
    await page.getByLabel("New password", { exact: true }).fill(password);
    await page.getByLabel("Repeat new password").fill(repeated);
    await page.getByRole("button", { name: "Change password" }).click();
  };
  const password = `${server.password} äöü`;
  const failure = page.getByRole("alert");
  await change(server.password, password, server.password);
  await expect(failure).toContainText("not the same");
  await change(password, password, password);
  await expect(failure).toContainText("current password is wrong");
  await change(server.password, password, password);
  await expect(page.getByText("The password has been changed.")).toBeVisible();

  await logIn(page, { ...server, password });
});

test("returns to the login when the session has ended", async ({ page, context, server }) => {
  await logIn(page, server);
  await context.clearCookies();
  await page.getByRole("button", { name: "Refresh" }).click();
  await expect(page.getByLabel("Password")).toBeVisible();
});

test("says that the server does not run", async ({ page, server }) => {
  await logIn(page, server);
  server.stopServer();
  await expect(async () => {
    await page.reload();
    await expect(page.getByRole("alert")).toBeVisible({ timeout: 1000 });
  }).toPass();
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
});

test.describe("on a small German screen", () => {
  test.use({ locale: "de-DE", viewport: { width: 320, height: 640 } });

  test("everything fits", async ({ page, server }) => {
    await page.goto(server.url);
    await expect(page.locator("html")).toHaveAttribute("lang", "de");
    await page.getByLabel("Name").fill("kim");
    await page.getByLabel("Passwort").fill(server.password);
    await page.getByRole("button", { name: "Anmelden" }).click();
    await expect(page.getByRole("heading", { name: "Übersicht" })).toBeVisible();
    await expect(page.getByRole("region")).toBeVisible();
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(320);
  });
});
