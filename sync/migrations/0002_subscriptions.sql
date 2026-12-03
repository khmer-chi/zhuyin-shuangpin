-- subscriptions: the paid sync plan, as verified with Apple or Google.
-- One row per store subscription: Apple's originalTransactionId, Google's purchase token
-- (a resubscription/upgrade gets a new token that names the old one in linkedPurchaseToken;
-- the old row is then dropped). A row belongs to the account that last reported it.
CREATE TABLE subscriptions (
  platform TEXT NOT NULL,          -- 'apple' | 'google' | 'dev' (local tests only)
  original_id TEXT NOT NULL,       -- Apple originalTransactionId / Google purchase token
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  product_id TEXT NOT NULL,        -- im.taiwan.zhuyin.sync.yearly | .monthly
  expires INTEGER NOT NULL,        -- ms since epoch (incl. a billing grace period)
  status TEXT NOT NULL,            -- active | grace | revoked | expired | hold | paused | pending
  environment TEXT,                -- Apple: Production | Sandbox; Google: Production | Test
  signed INTEGER NOT NULL,         -- when the store produced this info (ms); older info never overwrites newer
  updated INTEGER NOT NULL,
  PRIMARY KEY (platform, original_id)
);
CREATE INDEX subscriptions_account ON subscriptions(account_id);
