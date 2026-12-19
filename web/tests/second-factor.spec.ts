import { expect, type Page } from "@playwright/test";
import { createHmac } from "node:crypto";
import { logIn } from "./login.ts";
import { test } from "./server.ts";

/** What an app shows, `ahead` periods of 30 seconds from now. */
function codeOf(secret: string, ahead = 0): string {
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  const bits = [...secret].map((letter) => letters.indexOf(letter).toString(2).padStart(5, "0"));
  const bytes = bits.join("").match(/.{8}/g) ?? [];
  const period = Buffer.alloc(8);
  period.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30_000) + ahead));
  const key = Buffer.from(bytes.map((byte) => Number.parseInt(byte, 2)));
  const tag = createHmac("sha1", key).update(period).digest();
  const number = tag.readUInt32BE((tag.at(-1) ?? 0) & 15) & 0x7fffffff;
  return String(number % 1_000_000).padStart(6, "0");
}

async function prove(page: Page, password: string, code: string, action: string) {
  const button = page.getByRole("button", { name: action });
  // The previous page can have the same fields.
  await expect(button).toBeVisible();
  await page.getByLabel("Current password").fill(password);
  await page.getByLabel("Code", { exact: true }).fill(code);
  await button.click();
}

test("asks for a code after the second factor was set up", async ({ page, server }) => {
  await logIn(page, server);
  await page.getByRole("link", { name: "Change password" }).click();
  await page.getByRole("link", { name: "Second factor" }).click();
  await page.getByRole("button", { name: "Set up" }).click();
  await expect(page.getByRole("img", { name: "QR code" })).toBeVisible();
  const secret = (await page.locator("main code").textContent()) ?? "";
  const failure = page.getByRole("alert");
  await prove(page, server.password, "x", "Switch on");
  await expect(failure).toContainText("code is wrong");
  await prove(page, "wrong", codeOf(secret), "Switch on");
  await expect(failure).toContainText("password is wrong");
  const code = codeOf(secret);
  await prove(page, server.password, `${code.slice(0, 3)} ${code.slice(3)}`, "Switch on");

  const list = await page.getByLabel("Recovery codes").textContent();
  const recoveryCodes = list?.split("\n") ?? [];
  expect(recoveryCodes).toHaveLength(10);
  await page.getByRole("button", { name: "I have stored them" }).click();
  await expect(page.getByText("Unused recovery codes: 10")).toBeVisible();

  const logInAgain = async (proof: string) => {
    await page.getByRole("button", { name: "Log out" }).click();
    await page.getByLabel("Name").fill("kim");
    await page.getByLabel("Password").fill(server.password);
    await page.keyboard.press("Enter");
    await page.getByLabel("Code", { exact: true }).fill("x");
    await page.keyboard.press("Enter");
    await expect(failure).toContainText("code is wrong");
    await page.getByLabel("Code", { exact: true }).fill(proof);
    await page.keyboard.press("Enter");
    await expect(page.getByText("Unused recovery codes")).toBeVisible();
  };
  await logInAgain(codeOf(secret, 1));
  await logInAgain(recoveryCodes[0] ?? "");
  await expect(page.getByText("Unused recovery codes: 9")).toBeVisible();

  await page.getByRole("link", { name: "Change password" }).click();
  // Only this page has the field, the previous one also asks for the current password.
  await page.getByLabel("New password", { exact: true }).fill(server.password);
  await page.getByLabel("Current password").fill(server.password);
  await page.getByLabel("Repeat new password").fill(server.password);
  const change = page.getByRole("button", { name: "Change password" });
  await change.click();
  await page.getByLabel("Code", { exact: true }).fill("x");
  await change.click();
  await expect(failure).toContainText("code is wrong");
  await page.getByRole("link", { name: "Second factor" }).click();

  await prove(page, server.password, recoveryCodes[1] ?? "", "Switch off");
  await expect(page.getByRole("button", { name: "Set up" })).toBeVisible();
  await page.getByRole("button", { name: "Log out" }).click();
  await logIn(page, server);
});

test.describe("on a small German screen", () => {
  test.use({ locale: "de-DE", viewport: { width: 320, height: 640 } });

  test("the picture and the key fit", async ({ page, server }) => {
    await page.goto(`${server.url}#second-factor`);
    await page.getByLabel("Name").fill("kim");
    await page.getByLabel("Passwort").fill(server.password);
    await page.keyboard.press("Enter");
    await page.getByRole("button", { name: "Einrichten" }).click();
    await expect(page.getByRole("img")).toBeVisible();
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(320);
  });
});
