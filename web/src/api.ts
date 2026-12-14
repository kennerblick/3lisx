/** Only what the pages need. Everything is described in crates/admin/src/openapi.json. */

export interface Account {
  name: string;
  role: "read-only" | "operator" | "administrator";
}

export interface Status {
  version: string;
  started: string;
  configuration: string;
}

export interface Listener {
  name: string;
  address: string;
  protocol: "http" | "https";
}

export interface Certificate {
  name: string;
  chain?: string;
  key?: string;
  acme?: boolean;
}

export interface CertificateState extends Certificate {
  /** Both are missing as long as there is no certificate. */
  valid_from?: string;
  expires?: string;
}

export interface Upstream {
  name: string;
  servers: string[];
}

export interface Route {
  path: string;
  upstream?: string;
  root?: string;
  redirect?: string;
}

export interface Site {
  name?: string;
  hosts: string[];
  listeners: string[];
  certificate?: string;
  limit?: RequestLimit;
  max_body_mib?: number;
  /** An empty value removes the header. */
  headers?: Record<string, string>;
  route: Route[];
}

export interface RequestLimit {
  requests_per_second: number;
  burst: number;
}

/** New contents by name, `null` removes. */
export interface Edit {
  certificate?: Record<string, Certificate | null>;
  upstream?: Record<string, Upstream | null>;
  site?: Record<string, Site | null>;
}

export interface Problem {
  severity: "error" | "warning";
  at: string;
  message: string;
}

/** Of a security check. */
export interface Report {
  checked: string[];
  skipped: string[];
  findings: Finding[];
}

export interface Finding {
  id: string;
  severity: "important" | "recommended";
  summary: string;
  advice: string;
  host?: string;
  observed: string;
}

/** Of a check. */
export interface Result {
  valid: boolean;
  problems: Problem[];
}

export interface Configuration {
  text: string;
  /** Names this version when it is changed. */
  base: string;
}

/** An activation in the history. */
export interface Version {
  time: string;
  version: string;
  user: string;
  comment: string;
}

export interface Edited extends Result {
  configuration: string;
  /** The version that the change is based on. */
  base: string;
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

let sessionEnded = () => {};

/** Any request can find out that the session has ended. */
export function whenSessionEnds(action: () => void) {
  sessionEnded = action;
}

async function request(method: string, path: string, content?: unknown): Promise<Response> {
  return send(path, {
    method,
    headers: content === undefined ? {} : { "Content-Type": "application/json" },
    body: content === undefined ? null : JSON.stringify(content),
  });
}

async function send(path: string, options: RequestInit): Promise<Response> {
  const response = await fetch(`/api/v1${path}`, options);
  if (response.ok) {
    return response;
  }
  if (response.status === 401) {
    sessionEnded();
  }
  const { detail, problems } = (await response.json().catch(() => ({}))) as {
    detail?: string;
    problems?: Problem[];
  };
  const mistakes = problems?.map(({ at, message }) => `${at}: ${message}`) ?? [];
  const message = [detail ?? response.statusText, ...mistakes].join("\n");
  throw new ApiError(response.status, message);
}

export async function logIn(name: string, password: string): Promise<Account> {
  return (await request("POST", "/session", { name, password })).json();
}

export async function getAccount(): Promise<Account> {
  return (await request("GET", "/session")).json();
}

export async function logOut() {
  await request("DELETE", "/session");
}

export async function changePassword(current: string, password: string) {
  await request("PUT", "/session/password", { current, new: password });
}

export async function getStatus(): Promise<Status> {
  return (await request("GET", "/status")).json();
}

export async function getConfiguration(): Promise<Configuration> {
  const response = await request("GET", "/config");
  return { text: await response.text(), base: baseOf(response) };
}

export async function getVersions(): Promise<Version[]> {
  return (await request("GET", "/config/versions")).json();
}

/** An earlier version and whether it could be activated now. */
export async function getVersion(id: string): Promise<{ configuration: string } & Result> {
  const configuration = await (await request("GET", `/config/versions/${id}`)).text();
  const result = await send("/config/check", { method: "POST", body: configuration });
  return { configuration, ...(await result.json()) };
}

function baseOf(response: Response): string {
  return response.headers.get("ETag") ?? "";
}

export async function getSites(): Promise<Site[]> {
  return (await request("GET", "/sites")).json();
}

/** Asks for the site by its name. */
export async function scanSite(name: string): Promise<Report> {
  return (await request("POST", `/sites/${name}/scan`)).json();
}

export async function getListeners(): Promise<Listener[]> {
  return (await request("GET", "/listeners")).json();
}

export async function getCertificates(): Promise<CertificateState[]> {
  return (await request("GET", "/certificates")).json();
}

export async function getUpstreams(): Promise<Upstream[]> {
  return (await request("GET", "/upstreams")).json();
}

/** Only calculates the new configuration. */
export async function editConfiguration(edit: Edit): Promise<Edited> {
  const response = await request("POST", "/config/edit", edit);
  return { ...(await response.json()), base: baseOf(response) };
}

export async function activate({ configuration, base }: Edited, comment: string) {
  await send(`/config?${new URLSearchParams({ comment })}`, {
    method: "PUT",
    headers: { "Content-Type": "application/toml", "If-Match": base },
    body: configuration,
  });
}
