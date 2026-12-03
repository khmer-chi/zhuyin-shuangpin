-- pairings: moving the recovery code to a new device by QR code (see crates/zsp-sync/src/pair.rs).
-- The new device opens a slot; a device of the same account drops the code there, encrypted
-- to a key that only the new device has. Slots live 10 minutes and are deleted once read.
CREATE TABLE pairings (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  blob BLOB,
  created INTEGER NOT NULL
);
