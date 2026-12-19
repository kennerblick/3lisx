import { expect } from "@playwright/test";
import { createServer, request } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { logIn } from "./login.ts";
import { test } from "./server.ts";

/** Asks 3lisx itself, not the management. */
function ask(port: number, host: string): Promise<string> {
  return new Promise((resolve, reject) => {
    request({ host: "127.0.0.1", port, headers: { host } }, (response) => {
      const chunks: Buffer[] = [];
      response.on("data", (chunk: Buffer) => chunks.push(chunk));
      response.on("end", () => resolve(`${response.statusCode} ${Buffer.concat(chunks)}`));
    })
      .on("error", reject)
      .end();
  });
}

test("a site is created, changed and removed", async ({ page, server }) => {
  const backend = createServer((_, response) => response.end("from the backend"));
  await new Promise<void>((ready) => {
    backend.listen(0, "127.0.0.1", ready);
  });
  const address = `http://127.0.0.1:${(backend.address() as AddressInfo).port}`;
  try {
    await logIn(page, server);
    await page.getByRole("link", { name: "Sites" }).click();
    await page.getByRole("link", { name: "New site" }).click();
    await page.getByLabel("Name", { exact: true }).fill("shop");
    await page.getByLabel("Host names").fill("shop example not/a/host");
    await page.getByLabel("http (HTTP").check();
    await page.getByLabel("Address").fill(address);
    await page.getByRole("button", { name: "Check and compare" }).click();
    const hosts = page.getByLabel("Host names");
    await expect(hosts).toHaveAttribute("aria-invalid", "true");
    await expect(hosts).toHaveAccessibleDescription(/not\/a\/host/);

    await hosts.fill("shop.example");
    await page.getByRole("button", { name: "Check and compare" }).click();
    const comparison = page.getByRole("region", { name: "Changes" });
    await expect(comparison).toContainText('+ hosts = ["shop.example"]');
    await expect(comparison).toContainText(`+ servers = ["${address}"]`);
    expect(await ask(server.port, "shop.example")).not.toContain("backend");
    await page.getByLabel("Comment").fill("first & only");
    await page.getByRole("button", { name: "Activate" }).click();

    await page.getByRole("link", { name: "Change: shop" }).click();
    expect(await ask(server.port, "shop.example")).toBe("200 from the backend");
    await page.getByLabel("Target").selectOption("redirect to");
    await page.getByLabel("Address").fill("https://new.example{uri}");
    await page.getByLabel("Limit the requests of every client", { exact: true }).check();
    await page.getByLabel("Requests per second").fill("1");
    await page.getByLabel("At once").fill("1");
    await page.getByLabel("to this route in addition").check();
    await page.getByLabel("Requests per second").nth(1).fill("3");
    await page.getByLabel("At once").nth(1).fill("4");
    await page.getByLabel("Largest upload").fill("2000");
    await page.getByLabel("Compress answers of backends").check();
    await page.getByLabel("Keep answers of backends").check();
    await page.getByLabel("Log queries").uncheck();
    await page.getByLabel("Server", { exact: true }).check();
    await page.getByLabel("X-Frame-Options", { exact: true }).check();
    const frames = page.getByLabel("Value of X-Frame-Options");
    await frames.fill("ä");
    await page.getByRole("button", { name: "Check and compare" }).click();
    await expect(frames).toHaveAccessibleDescription(/visible ASCII/);
    await frames.fill("SAMEORIGIN");
    await page.getByRole("button", { name: "Check and compare" }).click();
    await expect(comparison).toContainText('- upstream = "shop"');
    await expect(comparison).toContainText("+ limit = { requests_per_second = 1, burst = 1 }");
    await expect(comparison).toContainText("+ limit = { requests_per_second = 3, burst = 4 }");
    await expect(comparison).toContainText("+ max_body_mib = 2000");
    await expect(comparison).toContainText("+ compress_backend = true");
    await expect(comparison).toContainText("+ cache = true");
    await expect(comparison).toContainText("+ log_query = false");
    await expect(comparison).toContainText(
      '+ headers = { Server = "", X-Frame-Options = "SAMEORIGIN" }',
    );
    await page.getByRole("button", { name: "Activate" }).click();
    await page.getByRole("link", { name: "Change: shop" }).click();
    await expect(page.getByLabel("Largest upload")).toHaveValue("2000");
    await expect(page.getByLabel("Compress answers of backends")).toBeChecked();
    await expect(page.getByLabel("Keep answers of backends")).toBeChecked();
    await expect(page.getByLabel("Log queries")).not.toBeChecked();
    await expect(frames).toHaveValue("SAMEORIGIN");
    await expect(page.getByLabel("Server", { exact: true })).toBeChecked();
    await expect(page.getByLabel("At once").first()).toHaveValue("1");
    await expect(page.getByLabel("At once").nth(1)).toHaveValue("4");
    expect(await ask(server.port, "shop.example")).toMatch(/^30/);
    expect(await ask(server.port, "shop.example")).toMatch(/^429/);

    await page.getByRole("button", { name: "Remove site" }).click();
    await expect(comparison).toContainText("- [[site]]");
    await page.getByRole("button", { name: "Activate" }).click();
    await expect(page.getByRole("link", { name: "New site" })).toBeVisible();
    await expect(page.getByText("shop.example")).toBeHidden();
  } finally {
    backend.close();
  }
});

test("HTTPS needs a certificate, which can be new", async ({ page, server }) => {
  await logIn(page, server);
  await page.goto(`${server.url}#new-site`);
  await page.getByLabel("Name", { exact: true }).fill("shop");
  await page.getByLabel("Host names").fill("shop.example");
  await expect(page.getByLabel("Certificate")).toBeHidden();
  await page.getByLabel("https (HTTPS").check();
  await page.getByLabel("Target").selectOption("files in");
  const directory = page.getByLabel("Directory");
  await directory.fill("/srv/does-not-exist");
  const check = page.getByRole("button", { name: "Check and compare" });
  await check.click();
  await expect(page.getByLabel("Certificate")).toHaveAttribute("aria-invalid", "true");
  await expect(directory).toHaveAccessibleDescription(/not an accessible directory/);
  await expect(page.getByLabel("Path")).toHaveAttribute("aria-invalid", "false");
  await page.getByLabel("Certificate").selectOption("New, obtained automatically");
  await directory.fill(tmpdir());
  await check.click();
  await expect(page.getByRole("region", { name: "Changes" })).toContainText("+ acme = true");
  await page.getByRole("button", { name: "Back" }).click();
  await expect(directory).toHaveValue(tmpdir());
});

test("a change by somebody else is not overwritten", async ({ page, context, server }) => {
  await logIn(page, server);
  const review = async (tab: typeof page, name: string) => {
    await tab.goto(`${server.url}#new-site`);
    await tab.getByLabel("Name", { exact: true }).fill(name);
    await tab.getByLabel("Host names").fill(`${name}.example`);
    await tab.getByLabel("http (HTTP").check();
    await tab.getByLabel("Address").fill("http://localhost:1");
    await tab.getByRole("button", { name: "Check and compare" }).click();
    await expect(tab.getByRole("button", { name: "Activate" })).toBeVisible();
  };
  const other = await context.newPage();
  await review(page, "mine");
  await review(other, "theirs");
  await other.getByRole("button", { name: "Activate" }).click();
  await expect(other.getByRole("link", { name: "Change: theirs" })).toBeVisible();
  await page.getByRole("button", { name: "Activate" }).click();
  await expect(page.getByRole("alert")).toContainText("Somebody else");

  await page.getByRole("button", { name: "Back" }).click();
  await page.getByRole("button", { name: "Check and compare" }).click();
  await page.getByRole("button", { name: "Activate" }).click();
  await expect(page.getByRole("link", { name: "Change: theirs" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Change: mine" })).toBeVisible();
});

test("a login is shown, and its removal is pointed out", async ({ page, server }) => {
  await logIn(page, server);
  await page.getByRole("link", { name: "Sites" }).click();
  await page.getByRole("link", { name: "Change: secure" }).click();
  const login = page.getByLabel("Login for this route");
  await expect(login).toHaveValue("authelia");

  await login.selectOption("none, open to everybody");
  await page.getByRole("button", { name: "Check and compare" }).click();
  const comparison = page.getByRole("region", { name: "Changes" });
  await expect(comparison).toContainText('- login = "authelia"');
  await expect(page.getByText(/needed a login until now/)).toBeVisible();

  await page.getByRole("button", { name: "Back" }).click();
  await page.getByLabel("Login for the site").selectOption("authelia");
  await page.getByRole("button", { name: "Check and compare" }).click();
  await expect(comparison).toContainText('+ login = "authelia"');
  await expect(page.getByText(/needed a login until now/)).toBeHidden();
});
