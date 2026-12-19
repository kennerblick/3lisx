import { test as base, expect } from "@playwright/test";
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { type AddressInfo, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

const target = process.env.CARGO_TARGET_DIR ?? join(import.meta.dirname, "../../target");
const program = join(target, "debug/3lisx");

export interface Server {
  url: string;
  /** Where sites are served over HTTP. */
  port: number;
  /** Of the user `kim`, an administrator. */
  password: string;
  /** Adds a user with this role and returns the password. */
  addUser: (name: string, role: string) => string;
  /** Ends the server, the management goes on. */
  stopServer: () => void;
}

const configuration = (
  storage: string,
  site: number,
  https: number,
  admin: number,
) => `# <script>alert(1)</script>
version = 1

[admin]
address = "127.0.0.1:${admin}"

[[listener]]
name = "http"
address = "127.0.0.1:${site}"
protocol = "http"

[[listener]]
name = "https"
address = "127.0.0.1:${https}"
protocol = "https"

[acme]
directory = "https://localhost:1/directory"
terms_of_service_agreed = true
storage = "${storage}"

[[certificate]]
name = "old"
chain = "${storage}/old.pem"
key = "${storage}/old.key"

[[upstream]]
name = "authelia"
servers = ["http://localhost:1"]

[[login]]
name = "authelia"
upstream = "authelia"
path = "/api/authz/auth-request"

[[site]]
name = "secure"
hosts = ["secure.example"]
listeners = ["https"]
certificate = "old"

[[site.route]]
path = "/"
login = "authelia"
redirect = "https://example.com/"

[[site]]
name = "front"
hosts = ["localhost"]
listeners = ["http"]

[[site.route]]
path = "/"
redirect = "https://example.com/${"long/".repeat(40)}"
`;

/** Almost at the end of its validity. */
function createCertificate(directory: string) {
  const day = 24 * 3600 * 1000;
  const time = (days: number) =>
    new Date(Date.now() + days * day).toISOString().replace(/[-:T]|\.\d+/g, "");
  const [chain, key] = [join(directory, "old.pem"), join(directory, "old.key")];
  execFileSync(
    "openssl",
    [
      ...["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-384", "-nodes"],
      ...["-subj", "/CN=secure.example", "-addext", "subjectAltName=DNS:secure.example"],
      ...["-addext", "basicConstraints=critical,CA:FALSE"],
      ...["-not_before", time(-80), "-not_after", time(5), "-out", chain, "-keyout", key],
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  chmodSync(key, 0o600);
}

/** All are taken before the first is given back, so they differ. */
async function freePorts(count: number): Promise<number[]> {
  const sockets = Array.from({ length: count }, () => createServer());
  for (const socket of sockets) {
    await once(socket.listen(0, "127.0.0.1"), "listening");
  }
  const ports = sockets.map((socket) => (socket.address() as AddressInfo).port);
  await Promise.all(sockets.map((socket) => once(socket.close(), "close")));
  return ports;
}

/** Resolves when the process listens. */
function start(command: string, config: string, env: NodeJS.ProcessEnv): Promise<ChildProcess> {
  const child = spawn(program, [command, config], { env, stdio: ["ignore", "pipe", "inherit"] });
  return new Promise((resolve, reject) => {
    createInterface(child.stdout).on("line", (line) => {
      if (JSON.parse(line).event === "listening") {
        resolve(child);
      }
    });
    child.on("error", reject);
    child.on("exit", () => reject(new Error(`3lisx ${command} has ended`)));
  });
}

/** Each test gets its own server with management and fails if the browser reports a problem. */
export const test = base.extend<{ server: Server }>({
  server: async ({ page }, provide) => {
    const directory = mkdtempSync(join(tmpdir(), "elisx-gui-"));
    const config = join(directory, "config.toml");
    const [site = 0, https = 0, admin = 0] = await freePorts(3);
    writeFileSync(config, configuration(directory, site, https, admin));
    createCertificate(directory);
    const environment = (state: string) => ({
      ...process.env,
      RUNTIME_DIRECTORY: directory,
      STATE_DIRECTORY: join(directory, state),
    });

    const problems: string[] = [];
    page.on("pageerror", (error) => problems.push(error.message));
    page.on("console", (message) => {
      if (/content.security.policy/i.test(message.text())) {
        problems.push(message.text());
      }
    });

    const processes: ChildProcess[] = [];
    try {
      const server = await start("run", config, environment("server"));
      processes.push(server);
      processes.push(await start("admin", config, environment("admin")));
      const addUser = (name: string, role: string) => {
        const password = execFileSync(program, ["user", "create", name, role], {
          env: environment("admin"),
          stdio: ["ignore", "pipe", "ignore"],
        });
        return password.toString().trim();
      };
      await provide({
        port: site,
        url: `https://127.0.0.1:${admin}/`,
        password: addUser("kim", "administrator"),
        addUser,
        stopServer: () => server.kill(),
      });
      expect(problems).toEqual([]);
    } finally {
      for (const child of processes) {
        child.kill();
      }
      rmSync(directory, { recursive: true, force: true });
    }
  },
});
