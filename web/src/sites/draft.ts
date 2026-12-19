import type { Certificate, Edit, Listener, Login, Route, Site, Upstream } from "../api.ts";

/** What a site can refer to. */
export interface Parts {
  sites: Site[];
  listeners: Listener[];
  certificates: Certificate[];
  upstreams: Upstream[];
  logins: Login[];
}

/** `server` becomes a new upstream with one server. */
export type Target = "server" | "upstream" | "root" | "redirect";

export interface DraftRoute {
  id: number;
  path: string;
  /** Empty for the one of the site, `PUBLIC` for none although the site has one. */
  login: string;
  target: Target;
  value: string;
}

export interface DraftLimit {
  rate: string;
  burst: string;
}

/** A site as the form shows it. */
export interface Draft {
  name: string;
  hosts: string;
  listeners: string[];
  certificate: string;
  /** For all routes without one of their own. */
  login: string;
  limit: DraftLimit | null;
  /** Empty for the default. */
  maxBody: string;
  compressBackend: boolean;
  cache: boolean;
  logQuery: boolean;
  headers: Record<string, string>;
  routes: DraftRoute[];
}

/** Stands for a certificate that does not exist yet. No real name contains a plus. */
export const AUTOMATIC = "+automatic";

/** No real name contains a plus. */
export const PUBLIC = "+public";

export const SUGGESTED_LIMIT: DraftLimit = { rate: "20", burst: "100" };

let lastId = 0;

export function newRoute(): DraftRoute {
  lastId += 1;
  return { id: lastId, path: "/", login: "", target: "server", value: "" };
}

export function newDraft(): Draft {
  return {
    name: "",
    hosts: "",
    listeners: [],
    certificate: "",
    login: "",
    limit: null,
    maxBody: "",
    compressBackend: false,
    cache: false,
    logQuery: true,
    headers: {},
    routes: [newRoute()],
  };
}

export function draftOf(site: Site): Draft {
  return {
    name: site.name ?? "",
    hosts: site.hosts.join(" "),
    listeners: site.listeners,
    certificate: site.certificate ?? "",
    login: site.login ?? "",
    limit: site.limit
      ? { rate: String(site.limit.requests_per_second), burst: String(site.limit.burst) }
      : null,
    maxBody: String(site.max_body_mib ?? ""),
    compressBackend: site.compress_backend ?? false,
    cache: site.cache ?? false,
    logQuery: site.log_query ?? true,
    headers: site.headers ?? {},
    routes: site.route.map((route) => ({
      ...newRoute(),
      path: route.path,
      login: route.public ? PUBLIC : (route.login ?? ""),
      ...targetOf(route),
    })),
  };
}

export function targetOf(route: Route): { target: Target; value: string } {
  if (route.upstream !== undefined) {
    return { target: "upstream", value: route.upstream };
  }
  if (route.root !== undefined) {
    return { target: "root", value: route.root };
  }
  return { target: "redirect", value: route.redirect ?? "" };
}

export function needsCertificate(draft: Draft, { listeners }: Parts): boolean {
  return listeners.some(
    ({ name, protocol }) => protocol === "https" && draft.listeners.includes(name),
  );
}

/** The entries of a route for its login. */
function protectionOf(login: string, ofSite: string): Pick<Route, "login" | "public"> {
  if (login === PUBLIC) {
    return ofSite ? { public: true } : {};
  }
  return login ? { login } : {};
}

/** The site together with the upstreams and the certificate that it needs in addition. */
export function editOf(draft: Draft, parts: Parts): Edit {
  const upstreams = new Map<string, Upstream>();
  const route = draft.routes.map(({ path, login, target, value }) => {
    const start = { path, ...protectionOf(login, draft.login) };
    if (target !== "server") {
      return { ...start, [target]: value };
    }
    const taken = [...parts.upstreams, ...upstreams.values()];
    const upstream = upstreams.get(value) ?? {
      name: freeName(draft.name, taken),
      servers: [value],
    };
    upstreams.set(value, upstream);
    return { ...start, upstream: upstream.name };
  });

  const site: Site = {
    hosts: draft.hosts.split(/[\s,]+/).filter(Boolean),
    listeners: draft.listeners,
    route,
  };
  if (draft.login) {
    site.login = draft.login;
  }
  if (draft.limit) {
    site.limit = {
      requests_per_second: Number(draft.limit.rate),
      burst: Number(draft.limit.burst),
    };
  }
  if (Object.keys(draft.headers).length > 0) {
    site.headers = draft.headers;
  }
  if (draft.maxBody) {
    site.max_body_mib = Number(draft.maxBody);
  }
  if (draft.compressBackend) {
    site.compress_backend = true;
  }
  if (draft.cache) {
    site.cache = true;
  }
  if (!draft.logQuery) {
    site.log_query = false;
  }
  const edit: Edit = { site: { [draft.name]: site } };
  if (upstreams.size > 0) {
    edit.upstream = Object.fromEntries([...upstreams.values()].map((one) => [one.name, one]));
  }
  if (needsCertificate(draft, parts) && draft.certificate === AUTOMATIC) {
    const name = freeName(draft.name, parts.certificates);
    edit.certificate = { [name]: { name, acme: true } };
    site.certificate = name;
  } else if (needsCertificate(draft, parts) && draft.certificate) {
    site.certificate = draft.certificate;
  }
  return edit;
}

function freeName(wanted: string, taken: { name: string }[]): string {
  let name = wanted;
  for (let number = 2; taken.some((part) => part.name === name); number++) {
    name = `${wanted}-${number}`;
  }
  return name;
}
