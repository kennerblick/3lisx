import type {
  Certificate,
  Edit,
  Listener,
  Login,
  RequestLimit,
  Route,
  Site,
  Upstream,
} from "../api.ts";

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

/** What a route answers: everything below its path, only the path, or one ending. */
export type Kind = "below" | "exact" | "ending";

export interface DraftRoute {
  id: number;
  path: string;
  kind: Kind;
  ending: string;
  /** Empty for the one of the site, `PUBLIC` for none although the site has one. */
  login: string;
  /** In addition to the one of the site. */
  limit: DraftLimit | null;
  /** Not in the form, only kept. */
  minClientRate?: number;
  /** Not in the form, only kept while the route has a backend. */
  idleSeconds?: number;
  target: Target;
  value: string;
  /** File names, only for `root`. Empty for the default. */
  index: string;
  /** Only for servers that speak FastCGI. */
  scriptRoot: string;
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
  /** Not in the form, only kept. */
  minClientRate?: number;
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
  return {
    id: lastId,
    path: "/",
    kind: "below",
    ending: "",
    login: "",
    limit: null,
    target: "server",
    value: "",
    index: "",
    scriptRoot: "",
  };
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
    limit: draftLimitOf(site),
    minClientRate: site.min_client_rate,
    maxBody: String(site.max_body_mib ?? ""),
    compressBackend: site.compress_backend ?? false,
    cache: site.cache ?? false,
    logQuery: site.log_query ?? true,
    headers: site.headers ?? {},
    routes: site.route.map((route) => ({
      ...newRoute(),
      path: route.path,
      ...kindOf(route),
      login: route.public ? PUBLIC : (route.login ?? ""),
      limit: draftLimitOf(route),
      minClientRate: route.min_client_rate,
      idleSeconds: route.idle_seconds,
      ...targetOf(route),
      index: route.index?.join(" ") ?? "",
      scriptRoot: route.script_root ?? "",
    })),
  };
}

function draftLimitOf({ limit }: { limit?: RequestLimit }): DraftLimit | null {
  return limit ? { rate: String(limit.requests_per_second), burst: String(limit.burst) } : null;
}

/** The entries of a site or route that limit its clients. */
function limitsOf(draft: Draft | DraftRoute): Pick<Site, "limit" | "min_client_rate"> {
  const { limit, minClientRate } = draft;
  return {
    ...(limit && {
      limit: { requests_per_second: Number(limit.rate), burst: Number(limit.burst) },
    }),
    ...(minClientRate !== undefined && { min_client_rate: minClientRate }),
  };
}

function kindOf({ exact, ending }: Route): { kind: Kind; ending: string } {
  if (ending !== undefined) {
    return { kind: "ending", ending };
  }
  return { kind: exact ? "exact" : "below", ending: "" };
}

/** For people, such as `/app`, `/app/*.php` or `= /app/a.php`. */
export function titleOf({ path, exact, ending }: Route): string {
  if (ending !== undefined) {
    return `${path.replace(/\/+$/, "")}/*${ending}`;
  }
  return exact ? `= ${path}` : path;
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

function scopeOf({ path, kind, ending }: DraftRoute): Pick<Route, "path" | "exact" | "ending"> {
  if (kind === "ending") {
    return { path, ending };
  }
  return kind === "exact" ? { path, exact: true } : { path };
}

/** Whether the servers of a route run scripts. */
export function speaksFastcgi({ target, value }: DraftRoute, upstreams: Upstream[]): boolean {
  const servers = upstreams.find(({ name }) => name === value)?.servers ?? [];
  const addresses = target === "upstream" ? servers : [value];
  return addresses.some((address) => address.startsWith("fastcgi://"));
}

function filesOf(route: DraftRoute, upstreams: Upstream[]): Pick<Route, "index" | "script_root"> {
  const index = wordsOf(route.index);
  if (route.target === "root") {
    return index.length > 0 ? { index } : {};
  }
  return speaksFastcgi(route, upstreams) ? { script_root: route.scriptRoot } : {};
}

function wordsOf(text: string): string[] {
  return text.split(/[\s,]+/).filter(Boolean);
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
  const route = draft.routes.map((one) => {
    const { idleSeconds, login, target, value } = one;
    const hasBackend = target === "server" || target === "upstream";
    const start = {
      ...scopeOf(one),
      ...protectionOf(login, draft.login),
      ...limitsOf(one),
      ...(hasBackend && idleSeconds !== undefined && { idle_seconds: idleSeconds }),
      ...filesOf(one, parts.upstreams),
    };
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
    hosts: wordsOf(draft.hosts),
    listeners: draft.listeners,
    ...limitsOf(draft),
    route,
  };
  if (draft.login) {
    site.login = draft.login;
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
