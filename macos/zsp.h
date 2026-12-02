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
void zsp_session_cancel(ZspSession *s);
char *zsp_session_preedit(const ZspSession *s);
char *zsp_session_candidates(const ZspSession *s, uint32_t limit);
char *zsp_session_select(ZspSession *s, uint32_t index);
char *zsp_session_commit(ZspSession *s);
char *zsp_session_commit_raw(ZspSession *s);
int32_t zsp_session_move(ZspSession *s, int32_t delta);
int32_t zsp_session_focus(const ZspSession *s, uint32_t *start, uint32_t *len);
int32_t zsp_session_forget(ZspSession *s, uint32_t index);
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
void zsp_string_free(char *p);
