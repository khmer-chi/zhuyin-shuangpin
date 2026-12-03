// Google Play: look up a subscription purchase with the Play Developer API
// (purchases.subscriptionsv2.get), authenticated as a service account whose JSON key is the
// Worker secret GOOGLE_PLAY_SERVICE_ACCOUNT.

export interface ServiceAccount {
  client_email: string;
  private_key: string;
  token_uri?: string;
}

/** The parts of a SubscriptionPurchaseV2 we use. */
export interface PlaySubscription {
  subscriptionState?: string;
  linkedPurchaseToken?: string;
  acknowledgementState?: string;
  testPurchase?: unknown;
  lineItems?: { productId?: string; expiryTime?: string }[];
}

export class PlayError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

const SCOPE = "https://www.googleapis.com/auth/androidpublisher";
const DEFAULT_TOKEN_URI = "https://oauth2.googleapis.com/token";
export const DEFAULT_API = "https://androidpublisher.googleapis.com";

let cached: { email: string; token: string; until: number } | undefined;

async function accessToken(sa: ServiceAccount): Promise<string> {
  const now = Date.now();
  if (cached && cached.email === sa.client_email && cached.until > now + 60_000) return cached.token;
  const enc = (o: unknown) => base64url(new TextEncoder().encode(JSON.stringify(o)));
  const tokenUri = sa.token_uri ?? DEFAULT_TOKEN_URI;
  const iat = Math.floor(now / 1000);
  const unsigned = `${enc({ alg: "RS256", typ: "JWT" })}.${enc({ iss: sa.client_email, scope: SCOPE, aud: tokenUri, iat, exp: iat + 3600 })}`;
  const pem = sa.private_key.replace(/-----[^-]+-----/g, "").replace(/\s+/g, "");
  const key = await crypto.subtle.importKey(
    "pkcs8",
    Uint8Array.from(atob(pem), (c) => c.charCodeAt(0)),
    { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const sig = new Uint8Array(await crypto.subtle.sign("RSASSA-PKCS1-v1_5", key, new TextEncoder().encode(unsigned)));
  const res = await fetch(tokenUri, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: `grant_type=${encodeURIComponent("urn:ietf:params:oauth:grant-type:jwt-bearer")}&assertion=${unsigned}.${base64url(sig)}`,
  });
  if (!res.ok) throw new PlayError(502, `Google token endpoint: ${res.status}`);
  const body = (await res.json()) as { access_token: string; expires_in?: number };
  cached = { email: sa.client_email, token: body.access_token, until: now + (body.expires_in ?? 3600) * 1000 };
  return body.access_token;
}

/** purchases.subscriptionsv2.get; PlayError(400) if Google doesn't know the token. */
export async function getSubscription(sa: ServiceAccount, api: string, packageName: string, purchaseToken: string): Promise<PlaySubscription> {
  const url = `${api}/androidpublisher/v3/applications/${encodeURIComponent(packageName)}/purchases/subscriptionsv2/tokens/${encodeURIComponent(purchaseToken)}`;
  const res = await fetch(url, { headers: { authorization: `Bearer ${await accessToken(sa)}` } });
  if (res.status === 400 || res.status === 404 || res.status === 410) throw new PlayError(400, "unknown purchase token");
  if (res.status === 401 || res.status === 403) throw new PlayError(503, "Play Developer API refused the service account");
  if (!res.ok) throw new PlayError(502, `Play Developer API: ${res.status}`);
  return (await res.json()) as PlaySubscription;
}

/** Our status for a subscriptionState. Entitled: active or grace, while not expired. */
export function playStatus(state: string | undefined): string {
  switch (state) {
    case "SUBSCRIPTION_STATE_ACTIVE":
    case "SUBSCRIPTION_STATE_CANCELED": // auto-renew off, still paid up until expiry
      return "active";
    case "SUBSCRIPTION_STATE_IN_GRACE_PERIOD":
      return "grace";
    case "SUBSCRIPTION_STATE_ON_HOLD":
      return "hold";
    case "SUBSCRIPTION_STATE_PAUSED":
      return "paused";
    case "SUBSCRIPTION_STATE_PENDING":
      return "pending";
    default:
      return "expired";
  }
}

function base64url(b: Uint8Array): string {
  let s = "";
  for (const x of b) s += String.fromCharCode(x);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
