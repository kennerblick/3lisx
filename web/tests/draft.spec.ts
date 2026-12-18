import { expect, test } from "@playwright/test";
import type { Site } from "../src/api.ts";
import { draftOf, editOf } from "../src/sites/draft.ts";

const PARTS = { sites: [], listeners: [], certificates: [], upstreams: [], logins: [] };

test("a form that is not changed keeps all logins", () => {
  const site: Site = {
    name: "shop",
    hosts: ["shop.example"],
    listeners: ["https"],
    login: "authelia",
    route: [
      { path: "/", upstream: "app" },
      { path: "/admin", login: "strict", upstream: "app" },
      { path: "/public", public: true, root: "/srv/public" },
    ],
  };
  const { name, ...content } = site;
  expect(editOf(draftOf(site), PARTS)).toEqual({ site: { [name ?? ""]: content } });
  // Without a login for the site, no route needs an exception.
  const { route } = editOf({ ...draftOf(site), login: "" }, PARTS).site?.shop ?? {};
  expect(route?.map((one) => one.public)).toEqual([undefined, undefined, undefined]);
  expect(route?.[1]?.login).toBe("strict");
});
