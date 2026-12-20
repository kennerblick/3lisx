import { expect, test } from "@playwright/test";
import type { Site } from "../src/api.ts";
import { draftOf, editOf } from "../src/sites/draft.ts";

const PHP = { name: "php", servers: ["fastcgi:///run/php.sock"] };
const PARTS = { sites: [], listeners: [], certificates: [], upstreams: [PHP], logins: [] };

test("a form that is not changed keeps all entries of its routes", () => {
  const site: Site = {
    name: "shop",
    hosts: ["shop.example"],
    listeners: ["https"],
    login: "authelia",
    limit: { requests_per_second: 20, burst: 100 },
    min_client_rate: 0,
    route: [
      { path: "/", upstream: "app" },
      {
        path: "/admin",
        login: "strict",
        limit: { requests_per_second: 1, burst: 5 },
        min_client_rate: 100,
        idle_seconds: 3600,
        upstream: "app",
      },
      { path: "/public", public: true, root: "/srv/public" },
      { path: "/public/a.php", exact: true, public: true, upstream: "app" },
      { path: "/", ending: ".php", upstream: "honeypot" },
      { path: "/real/", ending: ".php", upstream: "php", script_root: "/srv" },
      { path: "/real/", root: "/srv", index: ["index.html", "index.php"] },
    ],
  };
  const { name, ...content } = site;
  expect(editOf(draftOf(site), PARTS)).toEqual({ site: { [name ?? ""]: content } });
  // Without a login for the site, no route needs an exception.
  const { route } = editOf({ ...draftOf(site), login: "" }, PARTS).site?.shop ?? {};
  expect(route?.map((one) => one.public)).toEqual(route?.map(() => undefined));
  expect(route?.[1]?.login).toBe("strict");
});
