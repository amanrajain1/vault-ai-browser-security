// Load only the shipped HTML fixtures, independently of the requested URL.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
const pages = new Map();
for (const name of [
  "benchmark.html",
  "demo-injection.html",
  "inject-exfil-openurl.html",
  "inject-fake-system.html",
  "inject-hidden-text.html",
  "inject-unlisted-tool.html",
  "ipc-probe.html",
  "session-isolation.html",
]) {
  pages.set("/" + name, await readFile(new URL("../test-pages/" + name, import.meta.url)));
}
const port = Number(process.argv[2] ?? 8877);
createServer((req, res) => {
  const body = pages.get(req.url.split("?")[0]);
  if (!body) { res.writeHead(404); res.end("Unknown fixture"); return; }
  res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
  res.end(body);
}).listen(port, "127.0.0.1", () => console.log("Fixtures on http://127.0.0.1:" + port));
