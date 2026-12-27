// PROTOTYPE: node serve.mjs   then open http://localhost:8743
// Serves the player and passes a few read-only requests on to RomM (ROMM_URL, ROMM_TOKEN), so the token stays here.
import { createServer } from "node:http";
import { copyFile, mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";

const PORT = 8743;
const base = (process.env.ROMM_URL ?? "").replace(/\/+$/, "");
const token = process.env.ROMM_TOKEN;
if (!base || !token) {
  console.error("Set ROMM_URL and ROMM_TOKEN.");
  process.exit(1);
}

// Outside the repository, so removing a worktree does not remove anyone's progress.
const SAVES = process.env.RETROCLAWD_WEB_SAVES ?? join(homedir(), "retroclawd-web-saves");
const MAX_SAVE = 4 * 1024 * 1024;
await mkdir(SAVES, { recursive: true });

// Written beside the old file and renamed over it, so a crash leaves a whole file; the old one stays as .bak.
let writes = 0;
async function store(name, req) {
  const parts = [];
  let size = 0;
  for await (const part of req) {
    size += part.length;
    if (size > MAX_SAVE) throw new Error("save is too large");
    parts.push(part);
  }
  const path = join(SAVES, name), fresh = `${path}.${++writes}.tmp`;
  await writeFile(fresh, Buffer.concat(parts));
  await copyFile(path, `${path}.bak`).catch(() => {});
  await rename(fresh, path);
}

const here = (path) => new URL(path, import.meta.url);
const files = {
  "/": [here("web/index.html"), "text/html; charset=utf-8"],
  "/genesis_web.wasm": [here("target/wasm32-wasip1/release/genesis_web.wasm"), "application/wasm"],
};

async function romm(path) {
  const answer = await fetch(base + path, { headers: { authorization: `Bearer ${token}` } });
  if (!answer.ok) throw new Error(`RomM answered ${answer.status} to ${path.split("?")[0]}`);
  return answer;
}

let platform;
async function genesisPlatform() {
  platform ??= (await (await romm("/api/platforms")).json()).find((p) => ["genesis", "megadrive", "genesis-slash-megadrive"].includes(p.slug))?.id;
  if (!platform) throw new Error("RomM has no Genesis platform");
  return platform;
}

const covers = new Map();
async function games(query) {
  const ask = new URLSearchParams({ platform_ids: await genesisPlatform(), limit: "60", offset: String(Number(query.get("offset")) || 0), order_by: "name" });
  if (query.get("search")) ask.set("search_term", query.get("search"));
  const page = await (await romm(`/api/roms?${ask}`)).json();
  return {
    total: page.total,
    fetched: page.items.length,
    // The library also lists save files; they are not games.
    items: page.items.filter((g) => !/\.(srm|state)$/i.test(g.fs_name)).map((g) => {
      if (g.path_cover_small) covers.set(String(g.id), g.path_cover_small);
      return { id: g.id, name: g.name || g.fs_name, file: g.fs_name, cover: Boolean(g.path_cover_small) };
    }),
  };
}

createServer(async (req, res) => {
  const send = (status, type, body) => res.writeHead(status, { "content-type": type, "cache-control": "no-store" }).end(body);
  // Only this machine's own page: a site whose name resolves to 127.0.0.1 would otherwise read the library.
  if (![`localhost:${PORT}`, `127.0.0.1:${PORT}`].includes(req.headers.host)) return send(403, "text/plain", "no");
  const url = new URL(req.url, "http://localhost");
  try {
    const save = url.pathname.match(/^\/save\/(\d+)\/(sram|auto|state|refused)$/);
    if (save && req.method === "PUT" && req.headers.origin === `http://${req.headers.host}`) {
      await store(`${save[1]}.${save[2]}`, req);
      return send(204, "text/plain", "");
    }
    if (req.method !== "GET") return send(403, "text/plain", "no");
    if (save) {
      try {
        return send(200, "application/octet-stream", await readFile(join(SAVES, `${save[1]}.${save[2]}`)));
      } catch (error) {
        if (error.code === "ENOENT") return send(404, "text/plain", "no save yet");
        throw error;
      }
    }
    const file = files[url.pathname];
    if (file) return send(200, file[1], await readFile(file[0]));
    if (url.pathname === "/games") return send(200, "application/json", JSON.stringify(await games(url.searchParams)));
    const [, kind, id] = url.pathname.match(/^\/(rom|cover)\/(\d+)$/) ?? [];
    if (kind === "cover" && covers.has(id)) {
      const image = await romm(encodeURI(covers.get(id).split("?")[0]));
      return send(200, image.headers.get("content-type") ?? "image/png", Buffer.from(await image.arrayBuffer()));
    }
    if (kind === "rom") {
      const game = await (await romm(`/api/roms/${id}`)).json();
      if (game.platform_id !== (await genesisPlatform())) return send(404, "text/plain", "not a Genesis game");
      const content = await romm(`/api/roms/${id}/content/${encodeURIComponent(game.fs_name)}`);
      res.setHeader("x-game-name", encodeURIComponent(game.name || game.fs_name));
      return send(200, "application/octet-stream", Buffer.from(await content.arrayBuffer()));
    }
    send(404, "text/plain", "not found");
  } catch (error) {
    console.error(error.message);
    send(502, "text/plain", error.message);
  }
}).listen(PORT, "127.0.0.1", () => console.log(`http://localhost:${PORT}`));
