// Prints the results of bench/compare.sh as Markdown tables: the median of the rounds.
// Usage: node bench/compare.mjs <directory for the results>
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const raw = join(process.argv[2], "raw");
const scenarios = ["static-http", "static-https", "proxy-http", "proxy-https", "proxy-https-new", "text-br", "cached", "large-https", "large-http2"];
const pattern = new RegExp(`^(.+?)-(${scenarios.join("|")})-\\d+\\.json$`);

const processor = Object.fromEntries(
  readFileSync(join(process.argv[2], "processor.txt"), "utf8").trim().split("\n").map((line) => line.split(" ")),
);

const results = {};
for (const file of readdirSync(raw)) {
  const [, name, scenario] = file.match(pattern);
  const result = JSON.parse(readFileSync(join(raw, file), "utf8"));
  const statuses = Object.keys(result.statusCodeDistribution);
  if (statuses.join() !== "200") throw new Error(`${file}: statuses ${statuses}`);
  const requests = Object.values(result.statusCodeDistribution)[0];
  result.processor = Math.round((processor[file.replace(".json", "")] * 10000) / requests);
  ((results[name] ??= {})[scenario] ??= []).push(result);
}

function table(title, value) {
  console.log(`\n${title}, median (lowest–highest round)\n\n| Build | ${scenarios.join(" | ")} |`);
  console.log(`| --- |${" ---: |".repeat(scenarios.length)}`);
  for (const [name, measured] of Object.entries(results)) {
    const cells = scenarios.map((scenario) => {
      const values = measured[scenario].map(value).sort((a, b) => a - b);
      const middle = values.slice(Math.ceil(values.length / 2) - 1, Math.floor(values.length / 2) + 1);
      const median = Math.round((10 * (middle[0] + middle.at(-1))) / 2) / 10;
      const [low, high] = [values[0], values.at(-1)];
      return `${median.toLocaleString("en")} (${low.toLocaleString("en")}–${high.toLocaleString("en")})`;
    });
    console.log(`| ${name} | ${cells.join(" | ")} |`);
  }
}

table("Requests per second", (r) => Math.round(r.summary.requestsPerSec));
table("Latency p99 in milliseconds", (r) => Math.round(r.latencyPercentiles.p99 * 10000) / 10);
table("Processor time of the server per request in microseconds", (r) => r.processor);
