// App Store (StoreKit 2) signed data: verify a JWS whose header carries an x5c chain that
// ends in Apple Root CA - G3, the way Apple's App Store Server Library does it offline:
//   - x5c = [leaf, intermediate, root]; the root must be byte-for-byte Apple's (embedded here)
//   - each certificate is signed by the next one and valid at the payload's signedDate
//   - the intermediate has Apple's WWDR marker OID, the leaf the App Store signing marker OID
//   - the JWS (ES256) is signed by the leaf's key
// Used for StoreKit 2 transactions (Transaction.jwsRepresentation), renewal info, and
// App Store Server Notifications V2.

/** Apple Root CA - G3 (DER, base64). SHA-256 fingerprint
 *  63:34:3A:BF:B8:9A:6A:03:EB:B5:7E:9B:3F:5F:A7:BE:7C:4F:5C:75:6F:30:17:B3:A8:C4:88:C3:65:3E:91:79
 *  from https://www.apple.com/certificateauthority/AppleRootCA-G3.cer */
export const APPLE_ROOT_CA_G3 =
  "MIICQzCCAcmgAwIBAgIILcX8iNLFS5UwCgYIKoZIzj0EAwMwZzEbMBkGA1UEAwwSQXBwbGUgUm9vdCBDQSAtIEczMSYwJAYDVQQLDB1BcHBsZSBDZXJ0aWZpY2F0aW9uIEF1dGhvcml0eTETMBEGA1UECgwKQXBwbGUgSW5jLjELMAkGA1UEBhMCVVMwHhcNMTQwNDMwMTgxOTA2WhcNMzkwNDMwMTgxOTA2WjBnMRswGQYDVQQDDBJBcHBsZSBSb290IENBIC0gRzMxJjAkBgNVBAsMHUFwcGxlIENlcnRpZmljYXRpb24gQXV0aG9yaXR5MRMwEQYDVQQKDApBcHBsZSBJbmMuMQswCQYDVQQGEwJVUzB2MBAGByqGSM49AgEGBSuBBAAiA2IABJjpLz1AcqTtkyJygRMc3RCV8cWjTnHcFBbZDuWmBSp3ZHtfTjjTuxxEtX/1H7YyYl3J6YRbTzBPEVoA/VhYDKX1DyxNB0cTddqXl5dvMVztK517IDvYuVTZXpmkOlEKMaNCMEAwHQYDVR0OBBYEFLuw3qFYM4iapIqZ3r6966/ayySrMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgEGMAoGCCqGSM49BAMDA2gAMGUCMQCD6cHEFl4aXTQY2e3v9GwOAEZLuN+yRhHFD/3meoyhpmvOwgPUnPWTxnS4at+qIxUCMG1mihDK1A3UT82NQz60imOlM27jbdoXt2QfyFMm+YhidDkLF1vLUagM6BgD56KyKA==";

const OID_LEAF_MARKER = "1.2.840.113635.100.6.11.1";
const OID_INTERMEDIATE_MARKER = "1.2.840.113635.100.6.2.1";

export class JwsError extends Error {}

/** Verify a StoreKit JWS and return its payload. `roots`: trusted root certificates (DER). */
export async function verifyAppleJws<T extends { signedDate?: number }>(jws: string, roots: Uint8Array[]): Promise<T> {
  const parts = jws.split(".");
  if (parts.length !== 3) throw new JwsError("not a JWS");
  let header: { alg?: string; x5c?: string[] };
  let payload: T;
  try {
    header = JSON.parse(new TextDecoder().decode(b64(parts[0])));
    payload = JSON.parse(new TextDecoder().decode(b64(parts[1])));
  } catch {
    throw new JwsError("not a JWS");
  }
  if (header.alg !== "ES256" || !Array.isArray(header.x5c) || header.x5c.length !== 3) throw new JwsError("bad header");
  const [leaf, inter, root] = header.x5c.map((c) => parseCert(b64(c)));
  if (!roots.some((r) => equal(r, root.der))) throw new JwsError("untrusted root");

  const at = typeof payload.signedDate === "number" ? payload.signedDate : Date.now();
  for (const c of [leaf, inter, root]) {
    if (at < c.notBefore || at > c.notAfter) throw new JwsError("certificate not valid at signedDate");
  }
  if (!inter.extensions.includes(OID_INTERMEDIATE_MARKER)) throw new JwsError("not an Apple intermediate");
  if (!leaf.extensions.includes(OID_LEAF_MARKER)) throw new JwsError("not an App Store signing certificate");
  if (!equal(leaf.issuer, inter.subject) || !equal(inter.issuer, root.subject)) throw new JwsError("broken chain");
  if (!(await certSignedBy(leaf, inter)) || !(await certSignedBy(inter, root)) || !(await certSignedBy(root, root))) {
    throw new JwsError("bad certificate signature");
  }

  const key = await importEcKey(leaf);
  if (leaf.curve !== "P-256") throw new JwsError("bad leaf key");
  const sig = b64(parts[2]);
  const ok = await crypto.subtle.verify(
    { name: "ECDSA", hash: "SHA-256" },
    key,
    sig,
    new TextEncoder().encode(`${parts[0]}.${parts[1]}`),
  );
  if (!ok) throw new JwsError("bad signature");
  return payload;
}

// ---- X.509, just enough of it ----

interface Cert {
  der: Uint8Array;
  tbs: Uint8Array;
  sigAlg: string;
  signature: Uint8Array; // DER ECDSA-Sig-Value
  issuer: Uint8Array;
  subject: Uint8Array;
  spki: Uint8Array;
  curve: "P-256" | "P-384";
  notBefore: number;
  notAfter: number;
  extensions: string[];
}

interface Node {
  tag: number;
  start: number; // header start
  body: number; // content start
  end: number;
}

function node(b: Uint8Array, pos: number): Node {
  const tag = b[pos];
  let len = b[pos + 1];
  let body = pos + 2;
  if (len & 0x80) {
    const n = len & 0x7f;
    if (n === 0 || n > 4) throw new JwsError("bad DER");
    len = 0;
    for (let i = 0; i < n; i++) len = len * 256 + b[body + i];
    body += n;
  }
  const end = body + len;
  if (tag === undefined || end > b.length) throw new JwsError("bad DER");
  return { tag, start: pos, body, end };
}

function kids(b: Uint8Array, n: Node): Node[] {
  const out: Node[] = [];
  for (let p = n.body; p < n.end; ) {
    const c = node(b, p);
    out.push(c);
    p = c.end;
  }
  return out;
}

const raw = (b: Uint8Array, n: Node) => b.subarray(n.start, n.end);
const content = (b: Uint8Array, n: Node) => b.subarray(n.body, n.end);

function oid(bytes: Uint8Array): string {
  const out = [Math.floor(bytes[0] / 40), bytes[0] % 40];
  let v = 0;
  for (const x of bytes.subarray(1)) {
    v = v * 128 + (x & 0x7f);
    if (!(x & 0x80)) {
      out.push(v);
      v = 0;
    }
  }
  return out.join(".");
}

function time(b: Uint8Array, n: Node): number {
  const s = new TextDecoder().decode(content(b, n));
  const m = n.tag === 0x17 ? /^(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)Z$/.exec(s) : /^(\d{4})(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)Z$/.exec(s);
  if (!m) throw new JwsError("bad time");
  let y = Number(m[1]);
  if (n.tag === 0x17) y += y < 50 ? 2000 : 1900;
  return Date.UTC(y, Number(m[2]) - 1, Number(m[3]), Number(m[4]), Number(m[5]), Number(m[6]));
}

const CURVES: Record<string, "P-256" | "P-384"> = { "1.2.840.10045.3.1.7": "P-256", "1.3.132.0.34": "P-384" };
const HASHES: Record<string, string> = { "1.2.840.10045.4.3.2": "SHA-256", "1.2.840.10045.4.3.3": "SHA-384" };

function parseCert(der: Uint8Array): Cert {
  const top = node(der, 0);
  const [tbsN, algN, sigN] = kids(der, top);
  const t = kids(der, tbsN);
  const i = t[0].tag === 0xa0 ? 1 : 0; // explicit version
  const [, , issuerN, validityN, subjectN, spkiN] = t.slice(i);
  const [nb, na] = kids(der, validityN);
  const [spkiAlg] = kids(der, spkiN);
  const curveOid = oid(content(der, kids(der, spkiAlg)[1]));
  const curve = CURVES[curveOid];
  if (!curve) throw new JwsError("unsupported key");
  const extensions: string[] = [];
  const extsN = t.find((k) => k.tag === 0xa3);
  if (extsN) {
    for (const ext of kids(der, kids(der, extsN)[0])) extensions.push(oid(content(der, kids(der, ext)[0])));
  }
  const sigBits = content(der, sigN);
  return {
    der,
    tbs: raw(der, tbsN),
    sigAlg: oid(content(der, kids(der, algN)[0])),
    signature: sigBits.subarray(1), // skip the unused-bits byte
    issuer: raw(der, issuerN),
    subject: raw(der, subjectN),
    spki: raw(der, spkiN),
    curve,
    notBefore: time(der, nb),
    notAfter: time(der, na),
    extensions,
  };
}

function importEcKey(c: Cert): Promise<CryptoKey> {
  return crypto.subtle.importKey("spki", c.spki, { name: "ECDSA", namedCurve: c.curve }, false, ["verify"]);
}

/** DER ECDSA-Sig-Value → the fixed-size r‖s WebCrypto wants. */
function rawSignature(sig: Uint8Array, size: number): Uint8Array {
  const [r, s] = kids(sig, node(sig, 0)).map((n) => {
    let v = content(sig, n);
    while (v.length > size && v[0] === 0) v = v.subarray(1);
    if (v.length > size) throw new JwsError("bad signature");
    const out = new Uint8Array(size);
    out.set(v, size - v.length);
    return out;
  });
  const out = new Uint8Array(size * 2);
  out.set(r);
  out.set(s, size);
  return out;
}

async function certSignedBy(child: Cert, parent: Cert): Promise<boolean> {
  const hash = HASHES[child.sigAlg];
  if (!hash) return false;
  try {
    return await crypto.subtle.verify(
      { name: "ECDSA", hash },
      await importEcKey(parent),
      rawSignature(child.signature, parent.curve === "P-256" ? 32 : 48),
      child.tbs,
    );
  } catch {
    return false;
  }
}

function equal(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** base64 or base64url, padding optional */
export function b64(s: string): Uint8Array {
  const std = s.replace(/-/g, "+").replace(/_/g, "/");
  const bin = atob(std + "=".repeat((4 - (std.length % 4)) % 4));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}
