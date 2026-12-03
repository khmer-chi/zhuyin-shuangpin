// API test against a local server: `npx wrangler dev --port 8788` (with .dev.vars DEV_LOGIN=1),
// then `node test/api.mjs [base-url]`.
import assert from "node:assert/strict";

const BASE = process.argv[2] ?? "http://localhost:8788";

async function call(method, path, { token, body } = {}) {
  const res = await fetch(BASE + path, {
    method,
    headers: { ...(token && { authorization: `Bearer ${token}` }), ...(body && { "content-type": "application/json" }) },
    body: body && JSON.stringify(body),
  });
  return { status: res.status, body: await res.json() };
}

const who = `test-${Date.now()}`;
const login = async () => (await call("POST", "/v1/login", { body: { provider: "dev", subject: who } })).body.token;
const a = await login();
const b = await login(); // second device, same account

assert.equal((await call("GET", "/v1/dict")).status, 401, "needs login");
// Google client ids are configured: a garbage or forged token is refused, not a server error
assert.equal((await call("POST", "/v1/login", { body: { provider: "google", id_token: "x.y.z" } })).status, 401, "garbage token");
const fake = (o) => Buffer.from(JSON.stringify(o)).toString("base64url");
const forged = `${fake({ alg: "RS256", kid: "nope" })}.${fake({ iss: "https://accounts.google.com", aud: "x", exp: 9e9, sub: "1" })}.AAAA`;
assert.equal((await call("POST", "/v1/login", { body: { provider: "google", id_token: forged } })).status, 401, "unknown key");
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

// deleting the account removes the data; logging in again starts empty
await call("DELETE", "/v1/account", { token: b });
assert.equal((await call("GET", "/v1/dict", { token: b })).status, 401);
assert.deepEqual((await call("GET", "/v1/dict", { token: await login() })).body, { version: 0 });

console.log("ok");
