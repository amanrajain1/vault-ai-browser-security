// Tiny static server for /test-pages (hostile pages for injection testing).
// Usage: node scripts/serve-test-pages.mjs [port]
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../test-pages", import.meta.url));
const port = Number(process.argv[2] ?? 8877);

createServer(async (req, res) => {
  try {
    const path = decodeURIComponent(req.url.split("?")[0]);
    if (!/^[/][a-z0-9-]+[.]html$/i.test(path)) throw new Error("Unknown fixture");
    const file = join(root, path.slice(1));
    const body = await readFile(file);
    res.writeHead(200, {
      "content-type": file.endsWith(".html")
        ? "text/html; charset=utf-8"
        : "application/octet-stream",
    });
    res.end(body);
  } catch {
    res.writeHead(404);
    res.end("not found");
  }
}).listen(port, "127.0.0.1", () => console.log(`test-pages on http://127.0.0.1:${port}`));
