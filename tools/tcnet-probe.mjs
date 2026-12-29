// TCNet probe: what does a real PRO DJ LINK Bridge (or ShowKontrol) answer, and to which way of asking?
//
//   node tcnet-probe.mjs [address of the Bridge PC] [seconds to listen first, default 6]
//
// One file, no dependencies. Quit Resolume's TCNet input and the clip sequencer first. Works without players: a
// Bridge with nothing loaded should still announce itself and answer requests with an error code. Sends only
// opt-in/opt-out and data requests; it does not log in anywhere. Writes tcnet-probe.txt next to where it is run.
import dgram from "node:dgram";
import os from "node:os";
import fs from "node:fs";

const BASE = +(process.env.TCNET_PORT_BASE ?? 60000), ARGS = process.argv.slice(2);
const TARGET = ARGS.find(a => /^\d+(\.\d+){3}$/.test(a)), LISTEN = (+ARGS.find(a => /^\d+$/.test(a)) || 6) * 1000;
const TYPES = { 2: "metrics", 4: "metadata", 8: "beat grid", 12: "cues", 16: "small waveform", 32: "big waveform", 128: "artwork", 150: "mixer" };
const MSGS = { 2: "opt-in", 3: "opt-out", 5: "status", 10: "time sync", 13: "error", 20: "request", 30: "app data", 200: "data", 204: "file", 254: "time" };
const CODES = { 1: "request unknown", 13: "not possible", 14: "no data", 255: "OK" };
const lines = [], out = s => { console.log(s); lines.push(s); };
const save = () => fs.writeFileSync("tcnet-probe.txt", lines.join("\n") + "\n");
const sleep = ms => new Promise(r => setTimeout(r, ms));
const str = (b, o, n) => b.subarray(o, o + n).toString("latin1").split("\0")[0].trim();

const nets = Object.entries(os.networkInterfaces()).flatMap(([name, l]) => l.filter(a => a.family === "IPv4" && !a.internal).map(a => {
  const ip = a.address.split(".").map(Number), m = a.netmask.split(".").map(Number);
  return { name, ip: a.address, bcast: ip.map((v, i) => (v & m[i]) | (~m[i] & 255)).join("."), has: x => x.split(".").every((v, i) => (v & m[i]) === (ip[i] & m[i])) };
}));
out(`probe ${new Date().toISOString()} on ${os.platform()} ${os.release()}, node ${process.version}`);
for (const n of nets) out(`interface ${n.name}: ${n.ip} (broadcast ${n.bcast})`);
if (TARGET) out(`Bridge expected at ${TARGET}${nets.some(n => n.ip === TARGET) ? " = THIS PC (some values may come back as 0)" : nets.some(n => n.has(TARGET)) ? "" : " - NOT ON ANY LOCAL SUBNET"}`);

const id = 1 + Math.floor(Math.random() * 0xfffe), t0 = Date.now();
let seq = 0;
function packet(type, size) {
  const b = Buffer.alloc(size);
  b.writeUInt16LE(id, 0); b[2] = 3; b[3] = 5; b.write("TCN", 4); b[7] = type; b.write("SEQPROBE", 8);
  b[16] = seq++ & 255; b[17] = 4; b.writeUInt32LE(Number(process.hrtime.bigint() / 1000n % 1000000n), 20);
  return b;
}
const bind = (port, reuseAddr) => new Promise((res, rej) => {
  const s = dgram.createSocket({ type: "udp4", reuseAddr });
  s.once("error", rej);
  s.bind(port, () => { s.off("error", rej); s.on("error", () => {}); s.setBroadcast(true); res(s); });
});

const socks = [];
for (const p of [BASE, BASE + 1, BASE + 2]) {
  try { socks.push(await bind(p, true)); } catch (e) {
    out(`CANNOT LISTEN on UDP ${p}: ${e.code}`);
    out("  Either another program holds the port alone (Bridge or Resolume on this PC), or Windows has reserved it. Check:");
    out("    netsh int ipv4 show excludedportrange protocol=udp");
    out(`    netstat -ano -p udp | findstr ":${p}"`);
    save(); process.exit(1);
  }
}
let uni, uniPort = 65023;
for (; uniPort < 65100 && !uni; uniPort++) try { uni = await bind(uniPort, false); break; } catch { /* taken */ }
if (!uni) { out("no free unicast port"); save(); process.exit(1); }
try { uni.setRecvBufferSize(4 << 20); } catch { /* keep the default */ }
out(`listening on ${BASE}..${BASE + 2} and ${uniPort}`);

const loaded = new Set(); // layers 1..4 with a track length in the time packets
const nodes = new Map(), counts = new Map(), hooks = new Set();
const onMsg = local => (b, r) => {
  if (b.length < 24 || b.toString("latin1", 4, 7) !== "TCN" || b.readUInt16LE(0) === id) return;
  const nodeId = b.readUInt16LE(0), type = b[7], key = `${r.address}:${nodeId}`;
  const c = `${str(b, 8, 8)} ${MSGS[type] ?? "type " + type}${type === 200 ? " " + (TYPES[b[24]] ?? b[24]) : ""}, ${b.length} bytes, ${r.address}:${r.port} -> :${local}`;
  if (!counts.has(c)) counts.set(c, { n: 0, sample: b.subarray(0, 128).toString("hex") });
  counts.get(c).n++;
  if (type === 2 && b.length >= 68) {
    if (!nodes.has(key)) out(`node ${str(b, 8, 8)} "${str(b, 48, 16)}" by "${str(b, 32, 16)}" ${b[64]}.${b[65]}.${b[66]}, protocol ${b[2]}.${b[3]}, node type ${b[17]}, options ${b.readUInt16LE(18)}${b.readUInt16LE(18) & 1 ? " (NEEDS LOGIN for extended data)" : ""}, at ${r.address}:${b.readUInt16LE(26)}`);
    nodes.set(key, { key, name: str(b, 8, 8), address: r.address, port: b.readUInt16LE(26), nodeType: b[17] });
  }
  if (type === 254 && b.length >= 104) for (let i = 0; i < 4; i++) if (b.readUInt32LE(56 + i * 4)) loaded.add(i + 1);
  for (const h of hooks) h(key, type, b);
};
[...socks, uni].forEach(s => s.on("message", onMsg(s.address().port)));

function announce() {
  const b = packet(2, 68);
  b.writeUInt16LE(nodes.size, 24); b.writeUInt16LE(uniPort, 26); b.writeUInt16LE(Math.floor((Date.now() - t0) / 1000), 28);
  b.write("clip-sequencer", 32); b.write("tcnet probe", 48); b[65] = 1;
  for (const n of nets) socks[0].send(b, BASE, n.bcast);
  for (const n of nodes.values()) socks[0].send(b, n.port, n.address);
  if (TARGET) for (const p of [BASE, 65023]) socks[0].send(b, p, TARGET);
}
announce();
const timer = setInterval(announce, 1000);
await sleep(LISTEN);

const ROUTES = {
  "A from 60000, broadcast to 60000": (b, n) => socks[0].send(b, BASE, nets.find(x => x.has(n.address))?.bcast ?? "255.255.255.255"),
  "B from 60000, unicast": (b, n) => socks[0].send(b, n.port, n.address),
  "C from 65023+, unicast (0.6.0 does this)": (b, n) => uni.send(b, n.port, n.address),
};
// Masters (2), repeaters (8) and auto nodes (1) may answer; slaves don't.
const masters = [...nodes.values()].filter(n => n.nodeType !== 4);
if (!nodes.size) out("NO TCNET NODE FOUND. Is the Bridge running, with its TCNet interface set to this network?");
else if (!masters.length) out("only slave nodes found; set the Bridge's TCNet node mode to Auto or Master");
const layers = loaded.size ? [...loaded].sort() : [1];
if (masters.length) out(loaded.size ? `layers with a track: ${layers.join(", ")}` : "no layer has a track: 'no answer' below may just mean there is nothing to send");
for (const n of masters) for (const [route, send] of Object.entries(ROUTES)) {
  out(`\nrequests to ${n.name} at ${n.address}, route ${route}`);
  for (const [t, name] of Object.entries(TYPES)) for (const layer of layers) {
    const got = [];
    const h = (key, type, b) => {
      if (key !== n.key) return;
      if (type === 13 && b.length >= 30 && b[24] === +t) got.push(`error ${b.readUInt16LE(26)} (${CODES[b.readUInt16LE(26)] ?? "?"})`);
      if ((type === 200 || type === 204) && b[24] === +t && (b[25] === layer || b[25] === 0)) got.push(`${b.length} bytes`);
    };
    hooks.add(h);
    const b = packet(20, 26); b[24] = +t; b[25] = layer;
    send(b, n);
    await sleep(1500);
    hooks.delete(h);
    out(`  layer ${layer} ${name.padEnd(15)} ${got.length ? [...new Set(got)].join(", ") + (got.length > 1 ? ` (${got.length} packets)` : "") : "no answer"}`);
  }
}
clearInterval(timer);
const bye = packet(3, 28); bye.writeUInt16LE(uniPort, 26);
for (const n of nets) socks[0].send(bye, BASE, n.bcast);
out("\npackets seen:");
for (const [c, v] of [...counts].sort()) out(`  ${v.n} x ${c}\n    ${v.sample}`);
save();
console.log("\nsaved: tcnet-probe.txt");
await sleep(100);
process.exit(0);
