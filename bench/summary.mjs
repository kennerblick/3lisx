// Prints the results of bench/run.sh as Markdown tables: the median of the rounds.
// Usage: node bench/summary.mjs <directory for the results>
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const directory = process.argv[2];
const raw = join(directory, "raw");
const servers = ["3lisx", "nginx", "apache", "haproxy", "caddy", "traefik"];
const scenarios = ["static-http", "static-https", "proxy-http", "proxy-https", "proxy-https-new"];

const median = (values) => values.sort((a, b) => a - b)[Math.floor(values.length / 2)];

function rounds(server, scenario) {
  const pattern = new RegExp(`^${server}-${scenario}-\\d+\\.json$`);
  const names = readdirSync(raw).filter((name) => pattern.test(name));
  return names.map((name) => {
    const result = JSON.parse(readFileSync(join(raw, name), "utf8"));
    const statuses = Object.keys(result.statusCodeDistribution);
    if (statuses.join() !== "200" || result.summary.sizePerRequest !== 1024) {
      throw new Error(`${name}: statuses ${statuses}, size ${result.summary.sizePerRequest}`);
    }
    // Requests that are still open at the end of the time are cut off.
    const errors = Object.entries(result.errorDistribution ?? {});
    result.failed = errors.reduce((sum, [error, count]) => sum + (error === "aborted due to deadline" ? 0 : count), 0);
    return result;
  });
}

function table(title, value, showsRange = false) {
  console.log(`\n${title}\n\n| Server | ${scenarios.join(" | ")} |`);
  console.log(`| --- |${" ---: |".repeat(scenarios.length)}`);
  for (const server of servers) {
    const cells = scenarios.map((scenario) => {
      const results = rounds(server, scenario);
      if (results.length === 0) return "–";
      const values = results.map(value).sort((a, b) => a - b);
      const text = (number) => number.toLocaleString("en");
      const range = showsRange ? ` (${text(values[0])}–${text(values.at(-1))})` : "";
      return text(median(values)) + range;
    });
    console.log(`| ${server} | ${cells.join(" | ")} |`);
  }
}

table("Requests per second, median (lowest–highest round)", (r) => Math.round(r.summary.requestsPerSec), true);
table("Latency p99 in milliseconds, median of the rounds", (r) => Math.round(r.latencyPercentiles.p99 * 10000) / 10);
table("Failed requests, median of the rounds", (r) => r.failed);

const memory = readFileSync(join(directory, "memory.txt"), "utf8").trim().split("\n");
console.log("\nMemory after the measurements in MiB\n\n| Server | Resident |\n| --- | ---: |");
for (const line of memory) {
  const [server, kib] = line.split(" ");
  console.log(`| ${server} | ${Math.round(kib / 1024)} |`);
}
