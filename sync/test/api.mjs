// API test against a local server. Easiest: `test/run.sh` (fresh local D1, runs this twice:
// without and with REQUIRE_SUBSCRIPTION). By hand: `npx wrangler dev --port 8790 --env-file <(node
// test/env.mjs)`, then `node test/api.mjs [base-url]`. The purchase checks need the test env
// (fake Apple root, mock Play API that this script serves on MOCK_PORT); without it they're skipped.
import assert from "node:assert/strict";
import { createPrivateKey, createPublicKey, sign, verify, X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { MOCK_PORT } from "./env.mjs";

const BASE = process.argv[2] ?? "http://localhost:8790";
const fixture = (f) => readFileSync(new URL(`fixtures/${f}`, import.meta.url), "utf8");

async function call(method, path, { token, body } = {}) {
  const res = await fetch(BASE + path, {
    method,
    headers: { ...(token && { authorization: `Bearer ${token}` }), ...(body && { "content-type": "application/json" }) },
    body: body && JSON.stringify(body),
  });
  return { status: res.status, body: await res.json() };
}

// wait for `wrangler dev` to come up
for (let i = 0; ; i++) {
  try {
    if ((await fetch(BASE + "/")).ok) break;
  } catch {}
  if (i > 120) throw new Error(`no server at ${BASE}`);
  await new Promise((r) => setTimeout(r, 500));
}

const run = Date.now();
let n = 0;
const login = async (who) => (await call("POST", "/v1/login", { body: { provider: "dev", subject: who } })).body.token;
const fresh = () => login(`test-${run}-${n++}`);
const me = async (t) => (await call("GET", "/v1/me", { token: t })).body;

const who = `test-${run}`;
const a = await login(who);
const b = await login(who); // second device, same account
const required = (await me(a)).required;
console.log(`REQUIRE_SUBSCRIPTION ${required ? "on" : "off"}`);

assert.equal((await call("GET", "/v1/dict")).status, 401, "needs login");
assert.equal((await call("GET", "/v1/me")).status, 401, "me needs login");
// Google client ids are configured: a garbage or forged token is refused, not a server error
assert.equal((await call("POST", "/v1/login", { body: { provider: "google", id_token: "x.y.z" } })).status, 401, "garbage token");
const fake = (o) => Buffer.from(JSON.stringify(o)).toString("base64url");
const forged = `${fake({ alg: "RS256", kid: "nope" })}.${fake({ iss: "https://accounts.google.com", aud: "x", exp: 9e9, sub: "1" })}.AAAA`;
assert.equal((await call("POST", "/v1/login", { body: { provider: "google", id_token: forged } })).status, 401, "unknown key");

// ---- subscription gate ----
assert.deepEqual(await me(a), { subscribed: false, expires: null, platform: null, product_id: null, required });
if (required) {
  const r = await call("GET", "/v1/dict", { token: a });
  assert.equal(r.status, 402);
  assert.deepEqual(r.body, { error: "subscription required" });
  assert.equal((await call("PUT", "/v1/dict", { token: a, body: { version: 0, blob: "AQID" } })).status, 402);
  // a lapsed subscription doesn't count
  let m = (await call("POST", "/v1/purchase/dev", { token: a, body: { expires: Date.now() - 1000 } })).body;
  assert.equal(m.subscribed, false);
  assert.equal(m.platform, "dev");
  assert.equal((await call("GET", "/v1/dict", { token: b })).status, 402);
  m = (await call("POST", "/v1/purchase/dev", { token: a })).body;
  assert.equal(m.subscribed, true);
  assert.equal(m.product_id, "im.taiwan.zhuyin.sync.yearly");
  assert.ok(m.expires > Date.now());
}
assert.deepEqual((await call("GET", "/v1/dict", { token: a })).body, { version: 0 });

// first write, then the other device sees it
assert.deepEqual((await call("PUT", "/v1/dict", { token: a, body: { version: 0, blob: "AQID" } })).body, { version: 1 });
assert.deepEqual((await call("GET", "/v1/dict", { token: b })).body, { version: 1, blob: "AQID" });

// a stale write is refused with the current version
const stale = await call("PUT", "/v1/dict", { token: b, body: { version: 0, blob: "BAUG" } });
assert.equal(stale.status, 409);
assert.equal(stale.body.version, 1);
assert.deepEqual((await call("PUT", "/v1/dict", { token: b, body: { version: 1, blob: "BAUG" } })).body, { version: 2 });
assert.equal((await call("PUT", "/v1/dict", { token: a, body: { version: 1, blob: "AQID" } })).status, 409);

// bad input
assert.equal((await call("PUT", "/v1/dict", { token: a, body: { version: 2 } })).status, 400);
assert.equal((await call("PUT", "/v1/dict", { token: a, body: { version: 2, blob: "" } })).status, 413);

// logout ends only that session
await call("POST", "/v1/logout", { token: a });
assert.equal((await call("GET", "/v1/dict", { token: a })).status, 401);
assert.equal((await call("GET", "/v1/dict", { token: b })).status, 200);

// deleting the account removes the data and the subscription record; logging in again starts empty
await call("DELETE", "/v1/account", { token: b });
assert.equal((await call("GET", "/v1/dict", { token: b })).status, 401);
const again = await login(who);
assert.equal((await me(again)).platform, null);
if (required) assert.equal((await call("GET", "/v1/dict", { token: again })).status, 402);
else assert.deepEqual((await call("GET", "/v1/dict", { token: again })).body, { version: 0 });
// login and account deletion never need a subscription
assert.equal((await call("DELETE", "/v1/account", { token: again })).status, 200);

// ---- Apple: StoreKit 2 signed transactions, checked against the test root ----
const x5c = ["apple-leaf.pem", "apple-inter.pem", "apple-root.pem"].map((f) => new X509Certificate(fixture(f)).raw.toString("base64"));
const leafKey = createPrivateKey(fixture("apple-leaf.p8"));
function jws(payload, chain = x5c, key = leafKey) {
  const head = `${fake({ alg: "ES256", x5c: chain })}.${fake(payload)}`;
  return `${head}.${sign("sha256", Buffer.from(head), { key, dsaEncoding: "ieee-p1363" }).toString("base64url")}`;
}
const DAY = 86_400_000;
const otid = `2000000${run}`;
const tx = (o = {}) => ({
  transactionId: `${otid}${n++}`,
  originalTransactionId: otid,
  bundleId: "im.taiwan.zhuyin",
  productId: "im.taiwan.zhuyin.sync.yearly",
  type: "Auto-Renewable Subscription",
  purchaseDate: Date.now(),
  expiresDate: Date.now() + 365 * DAY,
  environment: "Sandbox",
  signedDate: Date.now(),
  ...o,
});
const apple = (t, signedTransaction) => call("POST", "/v1/purchase/apple", { token: t, body: { signedTransaction } });
const notify = (payload) => call("POST", "/v1/notifications/apple", { body: { signedPayload: jws(payload) } });
const notification = (type, t, renewal) => ({
  notificationType: type,
  notificationUUID: crypto.randomUUID(),
  signedDate: Date.now(),
  data: {
    bundleId: "im.taiwan.zhuyin",
    environment: "Sandbox",
    signedTransactionInfo: jws(t),
    ...(renewal && { signedRenewalInfo: jws(renewal) }),
  },
});

const testEnv = (await apple(await fresh(), jws(tx()))).status !== 400;
if (!testEnv) {
  console.log("skipping purchase checks: start the server with the test env (test/run.sh)");
} else {
  const p = await fresh();
  const bought = tx();
  let r = await apple(p, jws(bought));
  assert.equal(r.status, 200, JSON.stringify(r.body));
  assert.deepEqual(r.body, { subscribed: true, expires: bought.expiresDate, platform: "apple", product_id: "im.taiwan.zhuyin.sync.yearly", required });
  assert.equal((await call("GET", "/v1/dict", { token: p })).status, 200);

  // forged or foreign data is refused
  const [h, , s] = jws(tx()).split(".");
  assert.equal((await apple(p, `${h}.${fake(tx({ expiresDate: 9e12 }))}.${s}`)).status, 400, "tampered payload");
  assert.equal((await apple(p, jws(tx(), [x5c[0], x5c[1], x5c[1]]))).status, 400, "untrusted root");
  assert.equal((await apple(p, jws(tx(), [x5c[0], x5c[0], x5c[2]]))).status, 400, "chain without the intermediate");
  const otherKey = createPrivateKey(fixture("google-sa.pem")); // wrong key type and wrong signer
  assert.equal((await apple(p, jws(tx(), x5c, otherKey))).status, 400, "not signed by the leaf");
  assert.equal((await apple(p, jws(tx({ bundleId: "com.example" })))).status, 400, "other app");
  assert.equal((await apple(p, jws(tx({ productId: "im.taiwan.zhuyin.tip" })))).status, 400, "other product");
  assert.equal((await apple(p, "nope")).status, 400);
  assert.equal((await call("POST", "/v1/purchase/apple", { token: p, body: {} })).status, 400);
  assert.equal((await apple(undefined, jws(tx()))).status, 401);
  assert.equal((await call("POST", "/v1/notifications/apple", { body: { signedPayload: "x.y.z" } })).status, 400);

  // renewal notification moves the expiry; an older one doesn't undo it
  const renewed = tx({ expiresDate: bought.expiresDate + 365 * DAY, signedDate: Date.now() + 1000 });
  r = await notify(notification("DID_RENEW", renewed));
  assert.deepEqual(r.body, { ok: true, updated: true });
  assert.equal((await me(p)).expires, renewed.expiresDate);
  r = await notify(notification("DID_RENEW", tx({ signedDate: Date.now() - 60_000 })));
  assert.equal(r.body.updated, false);
  assert.equal((await me(p)).expires, renewed.expiresDate);

  // billing grace period: access until the grace period ends
  const lapsed = tx({ expiresDate: Date.now() - DAY, signedDate: Date.now() + 2000 });
  r = await notify(notification("DID_FAIL_TO_RENEW", lapsed, { originalTransactionId: otid, gracePeriodExpiresDate: Date.now() + 6 * DAY, signedDate: Date.now() }));
  assert.equal(r.body.updated, true);
  assert.equal((await me(p)).subscribed, true);

  // refund: revoked
  r = await notify(notification("REFUND", tx({ revocationDate: Date.now(), signedDate: Date.now() + 3000 })));
  assert.equal(r.body.updated, true);
  let m = await me(p);
  assert.equal(m.subscribed, false);
  assert.equal(m.platform, "apple");
  if (required) assert.equal((await call("GET", "/v1/dict", { token: p })).status, 402);

  // notifications about unknown subscriptions and test pings are fine
  assert.deepEqual((await notify(notification("SUBSCRIBED", tx({ originalTransactionId: "999" })))).body, { ok: true, updated: false });
  assert.equal((await notify({ notificationType: "TEST", signedDate: Date.now(), data: { bundleId: "im.taiwan.zhuyin" } })).status, 200);

  // 恢復購買 on another account moves the subscription there
  const q = await fresh();
  const restored = tx({ originalTransactionId: `${otid}9`, signedDate: Date.now() + 4000 });
  assert.equal((await apple(p, jws(restored))).body.subscribed, true);
  assert.equal((await apple(q, jws(restored))).body.subscribed, true);
  assert.equal((await me(p)).subscribed, false);
}

// ---- Google Play: purchases.subscriptionsv2 against a mock of the Play Developer API ----
const states = new Map([
  ["tok-active", { subscriptionState: "SUBSCRIPTION_STATE_ACTIVE", productId: "im.taiwan.zhuyin.sync.monthly", days: 30 }],
  ["tok-expired", { subscriptionState: "SUBSCRIPTION_STATE_EXPIRED", productId: "im.taiwan.zhuyin.sync.yearly", days: -1 }],
  ["tok-new", { subscriptionState: "SUBSCRIPTION_STATE_ACTIVE", productId: "im.taiwan.zhuyin.sync.yearly", days: 365, linked: "tok-active" }],
]);
const saPublic = createPublicKey(fixture("google-sa.pem"));
let issued = 0;
const mock = createServer((req, res) => {
  let data = "";
  req.on("data", (c) => (data += c));
  req.on("end", () => {
    const send = (status, o) => res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(o));
    if (req.url === "/token") {
      const assertion = new URLSearchParams(data).get("assertion") ?? "";
      const [h, c, s] = assertion.split(".");
      const claims = JSON.parse(Buffer.from(c, "base64url"));
      const ok = verify("sha256", Buffer.from(`${h}.${c}`), saPublic, Buffer.from(s, "base64url"));
      if (!ok || claims.scope !== "https://www.googleapis.com/auth/androidpublisher") return send(400, { error: "invalid_grant" });
      issued++;
      return send(200, { access_token: "mock-access", expires_in: 3600 });
    }
    const m = /^\/androidpublisher\/v3\/applications\/im\.taiwan\.zhuyin\/purchases\/subscriptionsv2\/tokens\/(.+)$/.exec(req.url);
    if (!m || req.headers.authorization !== "Bearer mock-access") return send(401, {});
    const st = states.get(decodeURIComponent(m[1]));
    if (!st) return send(400, { error: { message: "invalid token" } });
    send(200, {
      subscriptionState: st.subscriptionState,
      ...(st.linked && { linkedPurchaseToken: st.linked }),
      testPurchase: {},
      lineItems: [{ productId: st.productId, expiryTime: new Date(Date.now() + st.days * DAY).toISOString() }],
    });
  });
});
await new Promise((r) => mock.listen(MOCK_PORT, "127.0.0.1", r));
try {
  const g = await fresh();
  const google = (productId, purchaseToken) => call("POST", "/v1/purchase/google", { token: g, body: { productId, purchaseToken } });
  let r = await google("im.taiwan.zhuyin.sync.monthly", "tok-active");
  if (r.status === 503) {
    console.log("skipping Google checks:", r.body.error);
  } else {
    assert.equal(r.status, 200, JSON.stringify(r.body));
    assert.equal(r.body.subscribed, true);
    assert.equal(r.body.platform, "google");
    assert.equal(r.body.product_id, "im.taiwan.zhuyin.sync.monthly");
    assert.equal(issued, 1, "service-account JWT accepted once, then cached");
    assert.equal((await google("im.taiwan.zhuyin.sync.yearly", "tok-active")).status, 400, "product doesn't match the token");
    assert.equal((await google("im.taiwan.zhuyin.sync.monthly", "tok-nope")).status, 400, "unknown token");
    assert.equal((await google("com.example", "tok-active")).status, 400);
    assert.equal((await google("im.taiwan.zhuyin.sync.yearly", "")).status, 400);
    assert.equal((await call("POST", "/v1/purchase/google", { body: {} })).status, 401);

    // Real-time Developer Notification: Google says it expired; we re-check and agree
    const push = (purchaseToken, pkg = "im.taiwan.zhuyin") =>
      call("POST", "/v1/notifications/google?token=rtdn-test", {
        body: {
          message: { data: Buffer.from(JSON.stringify({ packageName: pkg, subscriptionNotification: { notificationType: 13, purchaseToken } })).toString("base64"), messageId: "1" },
          subscription: "projects/x/subscriptions/y",
        },
      });
    states.get("tok-active").subscriptionState = "SUBSCRIPTION_STATE_EXPIRED";
    states.get("tok-active").days = -1;
    assert.deepEqual((await push("tok-active")).body, { ok: true, updated: true });
    assert.equal((await me(g)).subscribed, false);
    assert.deepEqual((await push("tok-unknown")).body, { ok: true, updated: false });
    assert.deepEqual((await push("tok-active", "com.example")).body, { ok: true, ignored: true });
    assert.equal((await call("POST", "/v1/notifications/google", { body: {} })).status, 403, "needs the push token");

    // resubscribing: the new token replaces the old one
    r = await google("im.taiwan.zhuyin.sync.yearly", "tok-new");
    assert.equal(r.body.subscribed, true);
    assert.equal(r.body.product_id, "im.taiwan.zhuyin.sync.yearly");
    assert.deepEqual((await push("tok-active")).body, { ok: true, updated: false }, "old token was dropped");
    assert.equal((await google("im.taiwan.zhuyin.sync.yearly", "tok-expired")).body.subscribed, true, "an expired extra purchase doesn't hide the active one");
  }
} finally {
  mock.close();
}

// ---- pairing: the new device opens a slot, a device of the same account fills it, read once ----
{
  const id = "0123456789abcdef0123456789abcdef".replace(/./g, () => "0123456789abcdef"[Math.floor(Math.random() * 16)]);
  const other = await fresh();
  const pairWho = `pair-${run}`;
  const a = await login(pairWho), b = await login(pairWho);
  assert.equal((await call("PUT", `/v1/pair/${id}`, { token: b, body: { blob: "AQID" } })).status, 404, "no slot yet");
  assert.equal((await call("POST", "/v1/pair", { token: a, body: { id: "nope" } })).status, 400);
  assert.deepEqual((await call("POST", "/v1/pair", { token: a, body: { id } })).body, { ok: true });
  assert.deepEqual((await call("GET", `/v1/pair/${id}`, { token: a })).body, {}, "waiting");
  assert.equal((await call("GET", `/v1/pair/${id}`, { token: other })).status, 404, "other account can't read");
  assert.equal((await call("PUT", `/v1/pair/${id}`, { token: other, body: { blob: "AQID" } })).status, 403, "other account");
  assert.equal((await call("PUT", `/v1/pair/${id}`, { token: b, body: { blob: "x".repeat(400) } })).status, 413);
  assert.deepEqual((await call("PUT", `/v1/pair/${id}`, { token: b, body: { blob: "AQID" } })).body, { ok: true });
  assert.equal((await call("PUT", `/v1/pair/${id}`, { token: b, body: { blob: "BAUG" } })).status, 404, "only once");
  assert.deepEqual((await call("GET", `/v1/pair/${id}`, { token: a })).body, { blob: "AQID" });
  assert.equal((await call("GET", `/v1/pair/${id}`, { token: a })).status, 404, "read once");
}

// ---- Android tester sign-up: a plain form post, answered with a redirect back to the site ----
{
  const signup = (fields) =>
    fetch(BASE + "/v1/testers", { method: "POST", body: new URLSearchParams(fields), redirect: "manual" });
  let r = await signup({ email: ` Tester-${run}@Gmail.com `, website: "" });
  assert.equal(r.status, 303);
  assert.equal(r.headers.get("location"), "https://zhuyin.taiwan.im/android-thanks");
  r = await signup({ email: `tester-${run}@gmail.com` });
  assert.equal(r.headers.get("location"), "https://zhuyin.taiwan.im/android-thanks", "again: fine, stored once");
  r = await signup({ email: "not an email" });
  assert.equal(r.headers.get("location"), "https://zhuyin.taiwan.im/android-thanks?bad=1");
  r = await signup({ email: `bot-${run}@gmail.com`, website: "http://spam" });
  assert.equal(r.headers.get("location"), "https://zhuyin.taiwan.im/android-thanks", "honeypot: looks fine, not stored");
}

// the dev grant exists only with DEV_LOGIN (the production check is that it 404s without it)
assert.equal((await call("POST", "/v1/purchase/dev", { token: await fresh() })).status, 200);

console.log("ok");
