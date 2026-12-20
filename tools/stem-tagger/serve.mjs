// Stem tagger server: serves the tagger page and a library folder of WAVs, and saves tags next to them.
//
//   node tools/stem-tagger/serve.mjs <library-dir> [--port 8095]
//
// Then open http://127.0.0.1:8095. Listens on 127.0.0.1 only. Writes nothing but `<name>.labels.json` files
// inside the library folder (subfolders included). No dependencies beyond Node itself.

import { createServer } from "node:http";
import { readFile, writeFile, rename, readdir, stat } from "node:fs/promises";
import { createReadStream } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const portAt = args.indexOf("--port");
const port = portAt >= 0 ? Number(args[portAt + 1]) : 8095;
const rootArg = args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--port");
if (!rootArg) {
  console.error("usage: node tools/stem-tagger/serve.mjs <library-dir> [--port 8095]");
  process.exit(2);
}
const root = path.resolve(rootArg);
const here = path.dirname(fileURLToPath(import.meta.url));

/** Library-relative WAV path (forward slashes) to an absolute path inside the root, or null. */
function wavPath(rel) {
  if (typeof rel !== "string" || !/\.wav$/i.test(rel)) return null;
  const abs = path.resolve(root, rel);
  const inside = path.relative(root, abs);
  if (inside.startsWith("..") || path.isAbsolute(inside)) return null;
  return abs;
}

const sidecar = (wav, kind) => wav.replace(/\.wav$/i, `.${kind}.json`);

async function exists(p) {
  try {
    await stat(p);
    return true;
  } catch {
    return false;
  }
}

/** All WAVs under the root, with which sidecars exist and the labels' status. */
async function list(dir = root, out = []) {
  for (const e of await readdir(dir, { withFileTypes: true })) {
    const abs = path.join(dir, e.name);
    if (e.isDirectory()) {
      await list(abs, out);
    } else if (/\.wav$/i.test(e.name)) {
      const rel = path.relative(root, abs).split(path.sep).join("/");
      const labels = sidecar(abs, "labels");
      let status = null;
      if (await exists(labels)) {
        try {
          status = JSON.parse(await readFile(labels, "utf8")).status ?? "draft";
        } catch {
          status = "unreadable";
        }
      }
      out.push({ path: rel, labels: status, detected: await exists(sidecar(abs, "detected")) });
    }
  }
  return out.sort((a, b) => a.path.localeCompare(b.path));
}

function send(res, code, body, type = "application/json") {
  res.writeHead(code, { "Content-Type": type, "Cache-Control": "no-store" });
  res.end(typeof body === "string" || Buffer.isBuffer(body) ? body : JSON.stringify(body));
}

async function body(req, limit = 20 * 1024 * 1024) {
  const chunks = [];
  let n = 0;
  for await (const c of req) {
    n += c.length;
    if (n > limit) throw new Error("too large");
    chunks.push(c);
  }
  return Buffer.concat(chunks).toString("utf8");
}

const server = createServer(async (req, res) => {
  try {
    const url = new URL(req.url, "http://localhost");
    const file = url.searchParams.get("file");
    if (req.method === "GET" && (url.pathname === "/" || url.pathname === "/index.html")) {
      return send(res, 200, await readFile(path.join(here, "index.html")), "text/html; charset=utf-8");
    }
    if (req.method === "GET" && url.pathname === "/api/list") {
      return send(res, 200, { root, files: await list() });
    }
    const wav = wavPath(file);
    if (url.pathname.startsWith("/api/") && url.pathname !== "/api/list" && !wav) {
      return send(res, 400, { error: "bad file" });
    }
    if (req.method === "GET" && url.pathname === "/api/audio") {
      const st = await stat(wav);
      res.writeHead(200, { "Content-Type": "audio/wav", "Content-Length": st.size });
      return createReadStream(wav).pipe(res);
    }
    if (req.method === "GET" && (url.pathname === "/api/labels" || url.pathname === "/api/detected")) {
      const p = sidecar(wav, url.pathname.slice(5));
      if (!(await exists(p))) return send(res, 404, { error: "none" });
      return send(res, 200, await readFile(p, "utf8"));
    }
    if (req.method === "PUT" && url.pathname === "/api/labels") {
      if (!(await exists(wav))) return send(res, 404, { error: "no such wav" });
      const text = await body(req);
      const json = JSON.parse(text); // refuse anything that isn't JSON
      if (json.version !== 1) return send(res, 400, { error: "version must be 1" });
      const p = sidecar(wav, "labels");
      await writeFile(p + ".tmp", JSON.stringify(json, null, 1) + "\n");
      await rename(p + ".tmp", p);
      console.log(`saved ${path.relative(root, p)}`);
      return send(res, 200, { ok: true });
    }
    send(res, 404, { error: "not found" });
  } catch (e) {
    send(res, 500, { error: String(e.message ?? e) });
  }
});

server.listen(port, "127.0.0.1", () => {
  console.log(`stem tagger: http://127.0.0.1:${port}  (library ${root})`);
});
