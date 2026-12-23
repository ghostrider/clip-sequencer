// Deck view: shows what the DJ decks play (track, waveform, playhead, beat grid) in a browser page.
// Only talks to a DeckSource (sources/source.mjs); the DJ system is an adapter (--source, default stagelinq).
//
//   node tools/deck-view/serve.mjs [--port 8097] [--source stagelinq]
//
// Binds 127.0.0.1 only. Pushes state to the page over server-sent events (/events).
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { SOURCES } from "./sources/source.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const arg = (name, def) => { const i = process.argv.indexOf("--" + name); return i > 0 ? process.argv[i + 1] : def; };
const port = +arg("port", 8097), sourceName = arg("source", "stagelinq");
if (!SOURCES[sourceName]) { console.error(`unknown source "${sourceName}"; known: ${Object.keys(SOURCES).join(", ")}`); process.exit(2); }

const log = m => console.log(new Date().toLocaleTimeString(), m);
const Source = await SOURCES[sourceName]();
const source = new Source({ log });

let status = { connected: false, message: "starting" };
const decks = new Map(), positions = new Map();
const clients = new Set();
const send = (res, type, data) => res.write(`event: ${type}\ndata: ${JSON.stringify(data)}\n\n`);
const broadcast = (type, data) => { for (const c of clients) send(c, type, data); };

source.on("status", s => { status = s; log(s.message + (s.device ? ": " + s.device : "")); broadcast("status", s); });
source.on("deck", d => {
  decks.set(d.deck, d);
  broadcast("deck", d);
  if (d.trackKey) source.getTrack(d.trackKey).catch(e => log("track: " + e.message)); // fetch ahead
});
source.on("position", p => positions.set(p.deck, p));
// Positions go out at 20 Hz (the page interpolates between them).
setInterval(() => { if (clients.size && positions.size) broadcast("positions", [...positions.values()]); }, 50);

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://localhost");
  try {
    if (url.pathname === "/") {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
      return res.end(fs.readFileSync(path.join(here, "index.html")));
    }
    if (url.pathname === "/events") {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store", connection: "keep-alive" });
      clients.add(res);
      send(res, "status", status);
      for (const d of decks.values()) send(res, "deck", d);
      req.on("close", () => clients.delete(res));
      return;
    }
    if (url.pathname === "/api/track") {
      const t = await source.getTrack(url.searchParams.get("key"));
      res.writeHead(t ? 200 : 404, { "content-type": "application/json" });
      return res.end(JSON.stringify(t ?? { error: "not in the device's library (yet)" }));
    }
    res.writeHead(404).end();
  } catch (e) {
    res.writeHead(500, { "content-type": "application/json" }).end(JSON.stringify({ error: e.message }));
  }
});
server.listen(port, "127.0.0.1", () => log(`deck view on http://127.0.0.1:${port} (source: ${sourceName})`));
source.start();

const stop = async () => { log("stopping"); await source.close(); process.exit(0); };
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
