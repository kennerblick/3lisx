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
  const response = await fetch(`/api/v1${path}`, {
    method,
    headers: content === undefined ? {} : { "Content-Type": "application/json" },
    body: content === undefined ? null : JSON.stringify(content),
  });
  if (response.ok) {
    return response;
  }
  if (response.status === 401) {
    sessionEnded();
  }
  const problem = (await response.json().catch(() => ({}))) as { detail?: string };
  throw new ApiError(response.status, problem.detail ?? response.statusText);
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

export async function getConfiguration(): Promise<string> {
  return (await request("GET", "/config")).text();
}
