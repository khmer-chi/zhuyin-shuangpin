// The paid sync plan: verify App Store / Google Play subscriptions and keep one entitlement
// per account. Payment itself happens in the stores; we only keep product, expiry, status and
// the store's id for the subscription (table `subscriptions`, migrations/0002).

import { APPLE_ROOT_CA_G3, JwsError, b64, verifyAppleJws } from "./apple";
import { DEFAULT_API, PlayError, type ServiceAccount, getSubscription, playStatus } from "./google";
import { HttpError, json } from "./http";
import type { Env } from "./index";

export const PRODUCTS = ["im.taiwan.zhuyin.sync.yearly", "im.taiwan.zhuyin.sync.monthly"];
const DEFAULT_APP_ID = "im.taiwan.zhuyin";

export interface Entitlement {
  subscribed: boolean;
  /** ms since epoch, of the active subscription (or the latest one that lapsed); null if none */
  expires: number | null;
  platform: string | null;
  product_id: string | null;
  /** whether this server needs a subscription for sync (REQUIRE_SUBSCRIPTION) */
  required: boolean;
}

const ENTITLED = "status IN ('active', 'grace')";

export async function entitlement(account: string, env: Env): Promise<Entitlement> {
  const now = Date.now();
  const active = await env.DB.prepare(
    `SELECT platform, product_id, expires FROM subscriptions WHERE account_id = ? AND ${ENTITLED} AND expires > ? ORDER BY expires DESC LIMIT 1`,
  )
    .bind(account, now)
    .first<{ platform: string; product_id: string; expires: number }>();
  const row =
    active ??
    (await env.DB.prepare("SELECT platform, product_id, expires FROM subscriptions WHERE account_id = ? ORDER BY expires DESC LIMIT 1")
      .bind(account)
      .first<{ platform: string; product_id: string; expires: number }>());
  return {
    subscribed: !!active,
    expires: row?.expires ?? null,
    platform: row?.platform ?? null,
    product_id: row?.product_id ?? null,
    required: env.REQUIRE_SUBSCRIPTION === "1",
  };
}

interface Row {
  platform: string;
  originalId: string;
  productId: string;
  expires: number;
  status: string;
  environment: string | null;
  signed: number;
}

/** Record a subscription for `account` (the latest reporter owns it). Store info older than
 *  what we have doesn't overwrite it, but the account still moves (e.g. 恢復購買 on a new login). */
async function save(account: string, r: Row, env: Env): Promise<void> {
  const now = Date.now();
  await env.DB.prepare(
    `INSERT INTO subscriptions (platform, original_id, account_id, product_id, expires, status, environment, signed, updated)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT (platform, original_id) DO UPDATE SET
       account_id = excluded.account_id,
       product_id = CASE WHEN excluded.signed >= signed THEN excluded.product_id ELSE product_id END,
       expires = CASE WHEN excluded.signed >= signed THEN excluded.expires ELSE expires END,
       status = CASE WHEN excluded.signed >= signed THEN excluded.status ELSE status END,
       environment = CASE WHEN excluded.signed >= signed THEN excluded.environment ELSE environment END,
       signed = MAX(signed, excluded.signed),
       updated = excluded.updated`,
  )
    .bind(r.platform, r.originalId, account, r.productId, r.expires, r.status, r.environment, r.signed, now)
    .run();
}

/** Update a subscription we already know (store notifications don't say which account). */
async function refresh(r: Row, env: Env): Promise<boolean> {
  const res = await env.DB.prepare(
    `UPDATE subscriptions SET product_id = ?, expires = ?, status = ?, environment = ?, signed = ?, updated = ?
     WHERE platform = ? AND original_id = ? AND signed <= ?`,
  )
    .bind(r.productId, r.expires, r.status, r.environment, r.signed, Date.now(), r.platform, r.originalId, r.signed)
    .run();
  return res.meta.changes > 0;
}

async function body<T>(req: Request): Promise<Partial<T>> {
  const b = await req.json().catch(() => null);
  return b && typeof b === "object" ? (b as Partial<T>) : {};
}

// ---- Apple (StoreKit 2) ----

interface AppleTransaction {
  transactionId?: string;
  originalTransactionId?: string;
  bundleId?: string;
  productId?: string;
  type?: string;
  expiresDate?: number;
  revocationDate?: number;
  environment?: string;
  signedDate?: number;
}

interface AppleRenewal {
  originalTransactionId?: string;
  gracePeriodExpiresDate?: number;
  signedDate?: number;
}

function appleRoots(env: Env): Uint8Array[] {
  const roots = [b64(APPLE_ROOT_CA_G3)];
  if (env.DEV_LOGIN === "1" && env.APPLE_TEST_ROOT) roots.push(b64(env.APPLE_TEST_ROOT));
  return roots;
}

async function verifyApple<T extends { signedDate?: number }>(jws: unknown, env: Env): Promise<T> {
  if (typeof jws !== "string" || !jws) throw new HttpError(400, "signed data required");
  try {
    return await verifyAppleJws<T>(jws, appleRoots(env));
  } catch (e) {
    if (e instanceof JwsError) throw new HttpError(400, `invalid Apple signature: ${e.message}`);
    throw e;
  }
}

/** A verified transaction as a row; throws 400 if it isn't one of our subscriptions. */
function appleRow(t: AppleTransaction, env: Env, renewal?: AppleRenewal): Row {
  if (t.bundleId !== (env.APPLE_BUNDLE_ID ?? DEFAULT_APP_ID)) throw new HttpError(400, "wrong app");
  if (!t.productId || !PRODUCTS.includes(t.productId)) throw new HttpError(400, "unknown product");
  if (t.type !== "Auto-Renewable Subscription" || !t.originalTransactionId || typeof t.expiresDate !== "number") {
    throw new HttpError(400, "not a subscription");
  }
  let expires = t.expiresDate;
  let status = t.revocationDate ? "revoked" : "active";
  const grace = renewal?.originalTransactionId === t.originalTransactionId ? renewal.gracePeriodExpiresDate : undefined;
  if (status === "active" && typeof grace === "number" && grace > expires) {
    expires = grace; // billing retry with a grace period: keep access until it ends
    status = "grace";
  }
  return {
    platform: "apple",
    originalId: t.originalTransactionId,
    productId: t.productId,
    expires,
    status,
    environment: t.environment ?? null,
    signed: t.signedDate ?? Date.now(),
  };
}

export async function purchaseApple(account: string, req: Request, env: Env): Promise<Entitlement> {
  const { signedTransaction } = await body<{ signedTransaction: string }>(req);
  const t = await verifyApple<AppleTransaction>(signedTransaction, env);
  await save(account, appleRow(t, env), env);
  return entitlement(account, env);
}

interface AppleNotification {
  notificationType?: string;
  subtype?: string;
  signedDate?: number;
  data?: { bundleId?: string; signedTransactionInfo?: string; signedRenewalInfo?: string };
}

/** App Store Server Notifications V2: renewals, expiries, refunds, revocations. 200 tells Apple
 *  we have it; anything else makes it retry. */
export async function notifyApple(req: Request, env: Env): Promise<Response> {
  const { signedPayload } = await body<{ signedPayload: string }>(req);
  const n = await verifyApple<AppleNotification>(signedPayload, env);
  const data = n.data;
  if (!data?.signedTransactionInfo) return json({ ok: true, ignored: n.notificationType ?? "unknown" }); // e.g. TEST
  if (data.bundleId !== (env.APPLE_BUNDLE_ID ?? DEFAULT_APP_ID)) throw new HttpError(400, "wrong app");
  const t = await verifyApple<AppleTransaction>(data.signedTransactionInfo, env);
  const renewal = data.signedRenewalInfo ? await verifyApple<AppleRenewal>(data.signedRenewalInfo, env) : undefined;
  let row: Row;
  try {
    row = appleRow(t, env, renewal);
  } catch (e) {
    if (e instanceof HttpError) return json({ ok: true, ignored: e.message }); // not ours to track
    throw e;
  }
  const updated = await refresh(row, env);
  return json({ ok: true, updated });
}

// ---- Google Play ----

function serviceAccount(env: Env): ServiceAccount {
  if (!env.GOOGLE_PLAY_SERVICE_ACCOUNT) {
    throw new HttpError(503, "Google Play purchases are not configured on this server (GOOGLE_PLAY_SERVICE_ACCOUNT)");
  }
  try {
    const sa = JSON.parse(env.GOOGLE_PLAY_SERVICE_ACCOUNT) as ServiceAccount;
    if (!sa.client_email || !sa.private_key) throw new Error();
    return sa;
  } catch {
    throw new HttpError(503, "GOOGLE_PLAY_SERVICE_ACCOUNT is not a service account JSON key");
  }
}

async function playRow(purchaseToken: string, productId: string | undefined, env: Env): Promise<{ row: Row; linked?: string }> {
  const sa = serviceAccount(env);
  const api = env.DEV_LOGIN === "1" && env.GOOGLE_PLAY_API ? env.GOOGLE_PLAY_API : DEFAULT_API;
  let sub;
  try {
    sub = await getSubscription(sa, api, env.GOOGLE_PLAY_PACKAGE ?? DEFAULT_APP_ID, purchaseToken);
  } catch (e) {
    if (e instanceof PlayError) throw new HttpError(e.status, e.message);
    throw e;
  }
  const items = (sub.lineItems ?? []).filter((i) => i.productId && PRODUCTS.includes(i.productId));
  const item = productId ? items.find((i) => i.productId === productId) : items[0];
  if (!item) throw new HttpError(400, "unknown product");
  const expires = Math.max(...items.map((i) => Date.parse(i.expiryTime ?? "") || 0));
  return {
    row: {
      platform: "google",
      originalId: purchaseToken,
      productId: item.productId!,
      expires,
      status: playStatus(sub.subscriptionState),
      environment: sub.testPurchase ? "Test" : "Production",
      signed: Date.now(),
    },
    linked: sub.linkedPurchaseToken,
  };
}

export async function purchaseGoogle(account: string, req: Request, env: Env): Promise<Entitlement> {
  const { productId, purchaseToken } = await body<{ productId: string; purchaseToken: string }>(req);
  if (typeof productId !== "string" || !PRODUCTS.includes(productId)) throw new HttpError(400, "unknown product");
  if (typeof purchaseToken !== "string" || !purchaseToken) throw new HttpError(400, "purchaseToken required");
  const { row, linked } = await playRow(purchaseToken, productId, env);
  if (linked) {
    // the new purchase replaces the old one (resubscribe / plan change)
    await env.DB.prepare("DELETE FROM subscriptions WHERE platform = 'google' AND original_id = ?").bind(linked).run();
  }
  await save(account, row, env);
  return entitlement(account, env);
}

/** Pub/Sub push of Real-time Developer Notifications. The message only says which purchase
 *  token changed; we ask Google for its state, and only for tokens we already have, so a
 *  forged message can at most make us re-check a real subscription. */
export async function notifyGoogle(req: Request, env: Env): Promise<Response> {
  if (env.GOOGLE_RTDN_TOKEN && new URL(req.url).searchParams.get("token") !== env.GOOGLE_RTDN_TOKEN) {
    throw new HttpError(403, "bad token");
  }
  const { message } = await body<{ message: { data?: string } }>(req);
  let n: { packageName?: string; subscriptionNotification?: { purchaseToken?: string } };
  try {
    n = JSON.parse(new TextDecoder().decode(b64(message?.data ?? "")));
  } catch {
    throw new HttpError(400, "bad message");
  }
  const token = n.subscriptionNotification?.purchaseToken;
  if (!token || n.packageName !== (env.GOOGLE_PLAY_PACKAGE ?? DEFAULT_APP_ID)) return json({ ok: true, ignored: true });
  const known = await env.DB.prepare("SELECT 1 AS x FROM subscriptions WHERE platform = 'google' AND original_id = ?")
    .bind(token)
    .first("x");
  if (!known) return json({ ok: true, updated: false }); // the app reports new purchases itself
  const { row } = await playRow(token, undefined, env);
  return json({ ok: true, updated: await refresh(row, env) });
}

// ---- local tests ----

/** DEV_LOGIN only: give the account a subscription ({expires} ms, default 30 days ahead). */
export async function purchaseDev(account: string, req: Request, env: Env): Promise<Entitlement> {
  const { expires } = await body<{ expires: number }>(req);
  const now = Date.now();
  await save(
    account,
    {
      platform: "dev",
      originalId: account,
      productId: PRODUCTS[0],
      expires: typeof expires === "number" ? expires : now + 30 * 86_400_000,
      status: "active",
      environment: "Dev",
      signed: now,
    },
    env,
  );
  return entitlement(account, env);
}
