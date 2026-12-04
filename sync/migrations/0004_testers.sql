-- testers: Gmail addresses people leave on zhuyin.taiwan.im to join the Android closed test.
-- Added to the Play Console tester list by hand (Play has no API for email lists), then told
-- the opt-in link. `added` is set once that is done; rows are deleted on request.
CREATE TABLE testers (
  email TEXT PRIMARY KEY,
  created INTEGER NOT NULL,
  added INTEGER
);
