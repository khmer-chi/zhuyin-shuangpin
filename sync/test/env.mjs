// `node test/env.mjs` prints the env file for a local test server (wrangler dev --env-file):
// dev login, the fake Apple root and a fake Play service account pointed at api.mjs's mock.
import { X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const MOCK_PORT = 8791;

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const fixture = (f) => readFileSync(new URL(`fixtures/${f}`, import.meta.url), "utf8");
  const mock = `http://127.0.0.1:${MOCK_PORT}`;
  const sa = { type: "service_account", client_email: "test@zsp-test.iam.gserviceaccount.com", private_key: fixture("google-sa.pem"), token_uri: `${mock}/token` };
  console.log(
    [
      "DEV_LOGIN=1",
      `APPLE_TEST_ROOT=${new X509Certificate(fixture("apple-root.pem")).raw.toString("base64")}`,
      `GOOGLE_PLAY_SERVICE_ACCOUNT='${JSON.stringify(sa)}'`,
      `GOOGLE_PLAY_API=${mock}`,
      "GOOGLE_RTDN_TOKEN=rtdn-test",
    ].join("\n"),
  );
}
