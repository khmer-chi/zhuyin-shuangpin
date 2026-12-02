-- accounts: one per login identity (Google or Apple)
CREATE TABLE accounts (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  subject TEXT NOT NULL,
  created INTEGER NOT NULL,
  UNIQUE (provider, subject)
);

-- sessions: only the SHA-256 of the token is stored
CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  created INTEGER NOT NULL
);
CREATE INDEX sessions_account ON sessions(account_id);

-- dicts: the encrypted user dictionary; version goes up by one on every write
CREATE TABLE dicts (
  account_id TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  blob BLOB NOT NULL,
  updated INTEGER NOT NULL
);
