// 注音雙拼 sync server.
//
// Stores one encrypted blob per account: the user dictionary, encrypted on the
// device with a key the server never sees. The server only knows who is logged in
// (a Google or Apple account id) and the blob's version, used so two devices
// writing at once don't overwrite each other (compare-and-swap on `version`).
//
//   POST   /v1/login    {provider: "google"|"apple", id_token}  → {token}
//   GET    /v1/dict     → {version, blob} (blob = base64), or {version: 0} if none yet
//   PUT    /v1/dict     {version, blob} → {version}; 409 {version} if `version` is stale
//   POST   /v1/logout
//   POST   /v1/pair      {id}   → new device opens a pairing slot (10 minutes)
//   PUT    /v1/pair/{id} {blob} → a device of the same account leaves the encrypted code; 403 other account, 404 expired
//   GET    /v1/pair/{id}        → {blob} once (then the slot is gone), or {} while waiting
//   DELETE /v1/account  → deletes the account, its sessions, its data and its subscription records
//
// The paid sync plan (in-app subscription; typing stays free), see purchase.ts:
//   GET    /v1/me                    → {subscribed, expires, platform, product_id, required}
//   POST   /v1/purchase/apple        {signedTransaction}         → like /v1/me
//   POST   /v1/purchase/google       {productId, purchaseToken}  → like /v1/me
//   POST   /v1/notifications/apple   App Store Server Notifications V2 ({signedPayload})
//   POST   /v1/notifications/google  Play Real-time Developer Notifications (Pub/Sub push)
//
// Android closed test sign-up, from the site's plain HTML form (no script, no CORS):
//   POST   /v1/testers   form email=…  → 303 to zhuyin.taiwan.im/android-thanks (or /android-thanks?bad=1)
// With REQUIRE_SUBSCRIPTION="1", GET/PUT /v1/dict answer 402 without an active subscription.
// Login, logout, /v1/me, purchases and account deletion never need one.

import { HttpError, json } from "./http";
import { entitlement, notifyApple, notifyGoogle, purchaseApple, purchaseDev, purchaseGoogle } from "./purchase";

export interface Env {
  DB: D1Database;
  GOOGLE_CLIENT_IDS: string;
  APPLE_CLIENT_IDS: string;
  /** "1" only in local development (.dev.vars): allows provider "dev" with any subject */
  DEV_LOGIN?: string;
  /** "1": dict upload/download need an active subscription (402 otherwise) */
  REQUIRE_SUBSCRIPTION?: string;
  /** App Store bundle id and Play package name; both default to im.taiwan.zhuyin */
  APPLE_BUNDLE_ID?: string;
  GOOGLE_PLAY_PACKAGE?: string;
  /** secret: the Play service account's JSON key, for the Play Developer API */
  GOOGLE_PLAY_SERVICE_ACCOUNT?: string;
  /** secret: if set, the Pub/Sub push endpoint URL must end in ?token=<this> */
  GOOGLE_RTDN_TOKEN?: string;
  /** local tests only, honoured only with DEV_LOGIN=1: a test root CA (base64 DER), a mock Play API */
  APPLE_TEST_ROOT?: string;
  GOOGLE_PLAY_API?: string;
}

const MAX_BLOB = 1 << 20; // 1 MiB of ciphertext is tens of thousands of words

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    try {
      return await route(req, env);
    } catch (e) {
      if (e instanceof HttpError) return json({ error: e.message }, e.status);
      console.error(e);
      return json({ error: "internal" }, 500);
    }
  },
} satisfies ExportedHandler<Env>;

async function route(req: Request, env: Env): Promise<Response> {
  const { pathname } = new URL(req.url);
  const key = `${req.method} ${pathname}`;
  switch (key) {
    case "POST /v1/login":
      return login(req, env);
    case "GET /v1/dict":
      return getDict(await paid(await auth(req, env), env), env);
    case "PUT /v1/dict":
      return putDict(await paid(await auth(req, env), env), req, env);
    case "GET /v1/me":
      return json(await entitlement(await auth(req, env), env));
    case "POST /v1/purchase/apple":
      return json(await purchaseApple(await auth(req, env), req, env));
    case "POST /v1/purchase/google":
      return json(await purchaseGoogle(await auth(req, env), req, env));
    case "POST /v1/purchase/dev":
      if (env.DEV_LOGIN !== "1") break;
      return json(await purchaseDev(await auth(req, env), req, env));
    case "POST /v1/notifications/apple":
      return notifyApple(req, env);
    case "POST /v1/notifications/google":
      return notifyGoogle(req, env);
    case "POST /v1/logout": {
      await env.DB.prepare("DELETE FROM sessions WHERE token_hash = ?").bind(await tokenHash(req)).run();
      return json({ ok: true });
    }
    case "DELETE /v1/account": {
      const account = await auth(req, env);
      await env.DB.batch([
        env.DB.prepare("DELETE FROM dicts WHERE account_id = ?").bind(account),
        env.DB.prepare("DELETE FROM subscriptions WHERE account_id = ?").bind(account),
        env.DB.prepare("DELETE FROM pairings WHERE account_id = ?").bind(account),
        env.DB.prepare("DELETE FROM sessions WHERE account_id = ?").bind(account),
        env.DB.prepare("DELETE FROM accounts WHERE id = ?").bind(account),
      ]);
      return json({ ok: true });
    }
    case "POST /v1/pair":
      return pairOpen(await auth(req, env), req, env);
    case "POST /v1/testers":
      return testerSignup(req, env);
    case "GET /":
      return json({ service: "zhuyin-sync", ok: true });
  }
  const pair = /^\/v1\/pair\/([0-9a-f]{32})$/.exec(pathname);
  if (pair && req.method === "PUT") return pairSend(await auth(req, env), pair[1], req, env);
  if (pair && req.method === "GET") return pairPoll(await auth(req, env), pair[1], env);
  throw new HttpError(404, "not found");
}

// ---- Android closed test sign-up ----

const SITE = "https://zhuyin.taiwan.im";

async function testerSignup(req: Request, env: Env): Promise<Response> {
  const form = await req.formData().catch(() => null);
  const email = String(form?.get("email") ?? "").trim().toLowerCase();
  const back = (q = "") => Response.redirect(`${SITE}/android-thanks${q}`, 303);
  if (String(form?.get("website") ?? "") !== "") return back(); // honeypot: bots fill every field
  // a Google account address: Play matches testers by it
  if (email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return back("?bad=1");
  await env.DB.prepare("INSERT OR IGNORE INTO testers (email, created) VALUES (?, ?)").bind(email, Date.now()).run();
  return back();
}

// ---- pairing: the recovery code, end-to-end encrypted, from one device to another ----

const PAIR_TTL = 10 * 60 * 1000;
const MAX_PAIR_BLOB = 256;

async function pairOpen(account: string, req: Request, env: Env): Promise<Response> {
  const body = (await req.json().catch(() => null)) as { id?: string } | null;
  if (!body?.id || !/^[0-9a-f]{32}$/.test(body.id)) throw new HttpError(400, "id required");
  const now = Date.now();
  await env.DB.batch([
    env.DB.prepare("DELETE FROM pairings WHERE created < ?").bind(now - PAIR_TTL),
    env.DB.prepare("INSERT OR IGNORE INTO pairings (id, account_id, created) VALUES (?, ?, ?)").bind(body.id, account, now),
  ]);
  return json({ ok: true });
}

async function pairSlot(id: string, env: Env) {
  return env.DB.prepare("SELECT account_id, blob FROM pairings WHERE id = ? AND created >= ?")
    .bind(id, Date.now() - PAIR_TTL)
    .first<{ account_id: string; blob: ArrayBuffer | null }>();
}

async function pairSend(account: string, id: string, req: Request, env: Env): Promise<Response> {
  const body = (await req.json().catch(() => null)) as { blob?: string } | null;
  if (typeof body?.blob !== "string") throw new HttpError(400, "blob required");
  let blob: Uint8Array;
  try {
    blob = unbase64(body.blob);
  } catch {
    throw new HttpError(400, "blob must be base64");
  }
  if (blob.length === 0 || blob.length > MAX_PAIR_BLOB) throw new HttpError(413, "blob too large");
  const slot = await pairSlot(id, env);
  if (!slot || slot.blob) throw new HttpError(404, "expired");
  if (slot.account_id !== account) throw new HttpError(403, "other account");
  await env.DB.prepare("UPDATE pairings SET blob = ? WHERE id = ? AND blob IS NULL").bind(blob, id).run();
  return json({ ok: true });
}

async function pairPoll(account: string, id: string, env: Env): Promise<Response> {
  const slot = await pairSlot(id, env);
  if (!slot || slot.account_id !== account) throw new HttpError(404, "expired");
  if (!slot.blob) return json({});
  await env.DB.prepare("DELETE FROM pairings WHERE id = ?").bind(id).run();
  return json({ blob: base64(new Uint8Array(slot.blob)) });
}

// ---- login ----

async function login(req: Request, env: Env): Promise<Response> {
  const body = (await req.json().catch(() => null)) as { provider?: string; id_token?: string; subject?: string } | null;
  if (!body?.provider) throw new HttpError(400, "provider required");
  let subject: string;
  if (body.provider === "dev") {
    if (env.DEV_LOGIN !== "1" || !body.subject) throw new HttpError(403, "dev login disabled");
    subject = body.subject;
  } else if (body.provider === "google" || body.provider === "apple") {
    if (!body.id_token) throw new HttpError(400, "id_token required");
    subject = await verifyIdToken(body.provider, body.id_token, env);
  } else {
    throw new HttpError(400, "unknown provider");
  }

  const now = Date.now();
  await env.DB.prepare("INSERT OR IGNORE INTO accounts (id, provider, subject, created) VALUES (?, ?, ?, ?)")
    .bind(crypto.randomUUID(), body.provider, subject, now)
    .run();
  const account = await env.DB.prepare("SELECT id FROM accounts WHERE provider = ? AND subject = ?")
    .bind(body.provider, subject)
    .first<string>("id");
  const token = base64url(crypto.getRandomValues(new Uint8Array(32)));
  await env.DB.prepare("INSERT INTO sessions (token_hash, account_id, created) VALUES (?, ?, ?)")
    .bind(await sha256hex(token), account, now)
    .run();
  return json({ token });
}

async function auth(req: Request, env: Env): Promise<string> {
  const account = await env.DB.prepare("SELECT account_id FROM sessions WHERE token_hash = ?")
    .bind(await tokenHash(req))
    .first<string>("account_id");
  if (!account) throw new HttpError(401, "not logged in");
  return account;
}

/** The account, if it may sync: with REQUIRE_SUBSCRIPTION=1 that needs an active subscription. */
async function paid(account: string, env: Env): Promise<string> {
  if (env.REQUIRE_SUBSCRIPTION === "1" && !(await entitlement(account, env)).subscribed) {
    throw new HttpError(402, "subscription required");
  }
  return account;
}

async function tokenHash(req: Request): Promise<string> {
  const m = /^Bearer (\S+)$/.exec(req.headers.get("authorization") ?? "");
  if (!m) throw new HttpError(401, "not logged in");
  return sha256hex(m[1]);
}

// ---- the encrypted dictionary ----

async function getDict(account: string, env: Env): Promise<Response> {
  const row = await env.DB.prepare("SELECT version, blob FROM dicts WHERE account_id = ?")
    .bind(account)
    .first<{ version: number; blob: ArrayBuffer }>();
  if (!row) return json({ version: 0 });
  return json({ version: row.version, blob: base64(new Uint8Array(row.blob)) });
}

async function putDict(account: string, req: Request, env: Env): Promise<Response> {
  const body = (await req.json().catch(() => null)) as { version?: number; blob?: string } | null;
  if (typeof body?.version !== "number" || typeof body.blob !== "string") throw new HttpError(400, "version and blob required");
  let blob: Uint8Array;
  try {
    blob = unbase64(body.blob);
  } catch {
    throw new HttpError(400, "blob must be base64");
  }
  if (blob.length === 0 || blob.length > MAX_BLOB) throw new HttpError(413, "blob too large");

  const now = Date.now();
  const next = body.version + 1;
  // compare-and-swap: only the writer who saw the current version wins
  const res =
    body.version === 0
      ? await env.DB.prepare("INSERT OR IGNORE INTO dicts (account_id, version, blob, updated) VALUES (?, 1, ?, ?)")
          .bind(account, blob, now)
          .run()
      : await env.DB.prepare("UPDATE dicts SET version = ?, blob = ?, updated = ? WHERE account_id = ? AND version = ?")
          .bind(next, blob, now, account, body.version)
          .run();
  if (res.meta.changes === 1) return json({ version: next });
  const current = await env.DB.prepare("SELECT version FROM dicts WHERE account_id = ?").bind(account).first<number>("version");
  return json({ error: "stale version", version: current ?? 0 }, 409);
}

// ---- Google / Apple ID tokens ----

const ISSUERS = {
  google: { iss: ["accounts.google.com", "https://accounts.google.com"], jwks: "https://www.googleapis.com/oauth2/v3/certs" },
  apple: { iss: ["https://appleid.apple.com"], jwks: "https://appleid.apple.com/auth/keys" },
} as const;

/** Verify an OpenID Connect ID token (RS256) and return its subject. */
async function verifyIdToken(provider: "google" | "apple", token: string, env: Env): Promise<string> {
  const audiences = (provider === "google" ? env.GOOGLE_CLIENT_IDS : env.APPLE_CLIENT_IDS)
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  if (audiences.length === 0) throw new HttpError(503, `${provider} login not configured`);

  const parts = token.split(".");
  if (parts.length !== 3) throw new HttpError(401, "bad token");
  type Claims = { iss: string; aud: string | string[]; exp: number; sub: string };
  let header: { alg: string; kid: string };
  let claims: Claims;
  try {
    header = JSON.parse(new TextDecoder().decode(unbase64(parts[0])));
    claims = JSON.parse(new TextDecoder().decode(unbase64(parts[1])));
  } catch {
    throw new HttpError(401, "bad token"); // not base64url JSON: garbage, not a server fault
  }
  if (header.alg !== "RS256") throw new HttpError(401, "bad token");

  const keys = await fetchJwks(ISSUERS[provider].jwks);
  const jwk = keys.find((k) => k.kid === header.kid);
  if (!jwk) throw new HttpError(401, "unknown key");
  const key = await crypto.subtle.importKey("jwk", jwk, { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, false, ["verify"]);
  const ok = await crypto.subtle.verify(
    "RSASSA-PKCS1-v1_5",
    key,
    unbase64(parts[2]),
    new TextEncoder().encode(`${parts[0]}.${parts[1]}`),
  );
  const aud = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
  if (
    !ok ||
    !(ISSUERS[provider].iss as readonly string[]).includes(claims.iss) ||
    !aud.some((a) => audiences.includes(a)) ||
    claims.exp * 1000 < Date.now() ||
    !claims.sub
  ) {
    throw new HttpError(401, "bad token");
  }
  return claims.sub;
}

async function fetchJwks(url: string): Promise<(JsonWebKey & { kid?: string })[]> {
  const res = await fetch(url, { cf: { cacheTtl: 3600, cacheEverything: true } });
  if (!res.ok) throw new HttpError(502, "key server unavailable");
  return ((await res.json()) as { keys: (JsonWebKey & { kid?: string })[] }).keys;
}

// ---- encoding ----

async function sha256hex(s: string): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s)));
  return [...d].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function base64(b: Uint8Array): string {
  let s = "";
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
}

function base64url(b: Uint8Array): string {
  return base64(b).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** base64 or base64url, padding optional */
function unbase64(s: string): Uint8Array {
  const std = s.replace(/-/g, "+").replace(/_/g, "/");
  const bin = atob(std + "=".repeat((4 - (std.length % 4)) % 4));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}
