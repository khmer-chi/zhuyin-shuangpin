// C interface of crates/zsp-ffi. Strings returned must be freed with zsp_string_free.
#include <stdint.h>

typedef struct ZspSession ZspSession;

int32_t zsp_init(const char *data_dir);
// read-only dict.bin / lm.bin from resource_dir; user.json / settings.json in user_dir (iOS App Group)
int32_t zsp_init_with(const char *resource_dir, const char *user_dir);
ZspSession *zsp_session_new(void);
void zsp_session_free(ZspSession *s);
int32_t zsp_session_input(ZspSession *s, uint32_t key);
int32_t zsp_session_backspace(ZspSession *s);
int32_t zsp_session_is_composing(const ZspSession *s);
/** 1 when the next key is a final (a first key waits for its second). */
int32_t zsp_session_awaiting_final(const ZspSession *s);
void zsp_session_cancel(ZspSession *s);
char *zsp_session_preedit(const ZspSession *s);
char *zsp_session_candidates(const ZspSession *s, uint32_t limit);
char *zsp_session_select(ZspSession *s, uint32_t index);
char *zsp_session_commit(ZspSession *s);
char *zsp_session_commit_raw(ZspSession *s);
int32_t zsp_session_move(ZspSession *s, int32_t delta);
int32_t zsp_session_focus(const ZspSession *s, uint32_t *start, uint32_t *len);
int32_t zsp_session_forget(ZspSession *s, uint32_t index);
/* one letter per candidate: 's' sentence, 'l' learned word, 'w' other */
char *zsp_session_candidate_kinds(const ZspSession *s, uint32_t limit);
/* the keys out of `keys` the session would take now */
char *zsp_session_accepted_keys(const ZspSession *s, const char *keys);
/* conversion as characters; focused word (UTF-16) in start/len, len 0 if none */
char *zsp_session_inline(const ZspSession *s, uint32_t *start, uint32_t *len);
/* learned words: "word\tzhuyin\tcount" lines, most picked first */
char *zsp_user_words(uint32_t limit);
int32_t zsp_user_forget(const char *word, const char *zhuyin);
int32_t zsp_user_reset(void);
int32_t zsp_is_tone_key(uint32_t key);
int32_t zsp_set_scheme(const char *id);   // preset id or "custom"; saved to settings.json; 1 = ok
char *zsp_current_scheme(void);
char *zsp_schemes(void);                  // "id\tname" per line
int32_t zsp_tone_digits(void);            // 1 = plain digits type tones, Shift+digit picks; 0 = the reverse (default)
void zsp_set_tone_digits(int32_t on);
int32_t zsp_digit_keys(void);             // 1 = plain digits go to the input (tone setting, or 注音 symbols on digits)
int32_t zsp_is_scheme_key(uint32_t key);  // 1 = the scheme types something with this key
// 練習打字: start a word ("han\tzhuyin\tkeys" per character, NULL if this scheme can't type it;
// free with zsp_string_free), press a key (0 ignored, 1 right, 2 character done, 3 word done,
// negative: wrong, minus the wanted key), and the next wanted key (0 if none).
char *zsp_drill_start(const char *text, const char *reading);
int32_t zsp_drill_press(uint32_t key);
uint32_t zsp_drill_expected(void);
int32_t zsp_merge_user_file(const char *path); // merge another user.json in and save; 1 merged, 0 no file, -1 error
// 加密同步 (crates/zsp-sync). Blocking network calls: don't call them on the main thread.
// Status: 0 ok, or one of these.
#define ZSP_SYNC_BAD_ARGS    (-1)  // bad arguments / engine not started
#define ZSP_SYNC_NOT_LOGGED_IN (-2) // session expired or account deleted: log in again
#define ZSP_SYNC_WRONG_CODE  (-3)  // the cloud copy was encrypted with another recovery code
#define ZSP_SYNC_BAD_CODE    (-4)  // the recovery code is mistyped
#define ZSP_SYNC_NETWORK     (-5)
#define ZSP_SYNC_SERVER      (-6)
#define ZSP_SYNC_PAYMENT_REQUIRED (-7) // the server wants a subscription (HTTP 402)
#define ZSP_SYNC_CANCELLED   (-8)  // sign-in cancelled
#define ZSP_SYNC_NO_CLIENT_SECRET (-9) // this build has no Google desktop client secret
#define ZSP_SYNC_TIMED_OUT   (-10) // sign-in: the browser never came back
#define ZSP_SYNC_PAIR_EXPIRED (-11) // pairing: the QR code expired (10 minutes) or was already used
#define ZSP_SYNC_OTHER_ACCOUNT (-12) // pairing: the two devices are signed in to different accounts
#define ZSP_SYNC_NOT_OUR_QR  (-13) // pairing: the scanned QR code isn't one of ours
// The account's sync plan as JSON {"subscribed","expires" (ms|null),"platform","product_id","required"},
// or NULL with *status < 0. Free with zsp_string_free.
char *zsp_sync_me(const char *base_url, const char *token, int32_t *status);
// report a StoreKit 2 transaction (jwsRepresentation) for the server to verify; returns the plan like zsp_sync_me
char *zsp_sync_report_apple(const char *base_url, const char *token, const char *signed_transaction, int32_t *status);
// provider "google" or "apple"; returns the session token, or NULL with *status < 0 (status may be NULL)
char *zsp_sync_login(const char *base_url, const char *provider, const char *id_token, int32_t *status);
char *zsp_sync_new_code(void);                       // new recovery code "XXXX-XXXX-…" (8 groups of 4)
char *zsp_sync_normalize_code(const char *text);     // canonical form of a typed code, NULL if invalid
// sync the engine's user dictionary (and save user.json): >= 0 ok (bit 1 downloaded, bit 2 uploaded), < 0 status
int32_t zsp_sync_run(const char *base_url, const char *token, const char *code);
int32_t zsp_sync_logout(const char *base_url, const char *token);          // 0 or < 0 status
int32_t zsp_sync_delete_account(const char *base_url, const char *token);  // 0 or < 0 status
int32_t zsp_sync_has_data(const char *base_url, const char *token);        // 1 the account has a cloud copy, 0 not, < 0 status
// macOS only: Google sign-in in the default browser (loopback + PKCE); blocks up to 5 min.
// Returns Google's ID token for zsp_sync_login, or NULL with *status < 0.
char *zsp_sync_google_sign_in(int32_t *status);
void zsp_sync_cancel_sign_in(void);

// Moving the recovery code by QR code. New device: state = zsp_pair_new(); zsp_sync_pair_open;
// show zsp_pair_qr_text(state); poll zsp_sync_pair_poll every ~2 s (NULL + status 0 = waiting).
// Device with the code: scan; zsp_qr_kind 1 → zsp_sync_pair_send, 2 → zsp_qr_code.
// Computers show zsp_code_qr_text(code) for a phone to scan. Strings: free with zsp_string_free.
char *zsp_pair_new(void);
char *zsp_pair_qr_text(const char *state);
int32_t zsp_sync_pair_open(const char *base_url, const char *token, const char *state);
char *zsp_sync_pair_poll(const char *base_url, const char *token, const char *state, int32_t *status);
int32_t zsp_qr_kind(const char *text);           // 1 pairing request, 2 recovery code, 0 neither
char *zsp_qr_code(const char *text);             // the code in a code QR, or NULL
int32_t zsp_sync_pair_send(const char *base_url, const char *token, const char *qr_text, const char *code);
char *zsp_code_qr_text(const char *code);
char *zsp_qr_modules(const char *text, int32_t *width); // width*width chars of '1' dark / '0' light
void zsp_string_free(char *p);
