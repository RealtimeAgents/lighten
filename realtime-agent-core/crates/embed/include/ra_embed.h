// The gate and the core inside a shell's process.
//
// The shell tells what happens on the machine with ra_event and does what the command callback
// says. Both carry JSON: events are tagged by "event", commands by "do"; see the Rust types
// ShellEvent and ShellCommand in crates/embed/src/messages.rs.
//
// A fault in the library itself (a panic) does not end the app. The session it was at work for is over:
// the callback is told to "abort" what is under way and to "release" what is down, and then that it
// "ended", with why; what comes for that session after it does nothing, and ra_stop frees it as any
// other. A function that is for no session returns what it does where it fails.
#ifndef RA_EMBED_H
#define RA_EMBED_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct ra_session ra_session;

// The shell's store for the one secret the library keeps between runs: the ChatGPT sign-in, as
// JSON text. On the Mac it is an item of the login keychain. The library calls these from threads
// of its own, so whatever is behind `context` must be safe for that; all three are required.
typedef struct ra_secret_store {
    void *context;
    // Hands what is kept to `found` (valid only during that call) and returns true; returns true
    // without calling it when nothing is kept, and false when the store could not be read.
    bool (*load)(void *context, void *out,
                 void (*found)(void *out, const uint8_t *value, size_t len));
    // Keeps `value` in place of what was kept; false when the store refused.
    bool (*save)(void *context, const uint8_t *value, size_t len);
    // Removes what is kept, and returns true also when nothing was; false when the store refused.
    bool (*remove)(void *context);
} ra_secret_store;

// Called from threads of the library's own, one call at a time, in the order the commands are to
// be carried out. `json` is valid only during the call. The callback must return quickly and must
// not call ra_event or ra_stop itself: hand the command to a queue.
typedef void (*ra_command_fn)(void *context, const uint8_t *json, size_t len);

// Starts a session. `config_json` is the app's configuration, `hello_json` the protocol's hello
// message without its "type", `now_us` the shell's clock at the call: the session's clock runs on
// from it. `secrets` is where the configuration's ChatGPT models find their sign-in; NULL when
// the shell keeps none. Returns NULL when the configuration cannot work, with the reason in
// `*error` (free it with ra_string_free).
ra_session *ra_start(const uint8_t *config_json, size_t config_len,
                     const uint8_t *hello_json, size_t hello_len,
                     uint64_t now_us,
                     const ra_secret_store *secrets,
                     ra_command_fn command, void *context,
                     char **error);

// Something happened on the machine. `block` is a frame's JPEG or audio samples; NULL and 0
// otherwise. Returns false when the JSON is not an event; nothing happens then.
bool ra_event(ra_session *session, const uint8_t *json, size_t json_len,
              const uint8_t *block, size_t block_len);

// The session's clock, in microseconds.
uint64_t ra_now_us(const ra_session *session);

// The file the session's records go to, one no other session writes to; NULL when the
// configuration keeps none. Free it with ra_string_free.
char *ra_records_file(const ra_session *session);

// Ends the session and frees it. No command is delivered after it returns.
void ra_stop(ra_session *session);

// Called once, before the first ra_start: a session whose configuration has `browser` on can then
// hand jobs to a browser of its own, one of the user's without a window and with another profile
// (crates/browser). Without this call no session has one, whatever its configuration says.
void ra_use_browser(void);

// Opens that browser with its window at `address`, for the user to sign in there by themselves; it
// stays signed in for the jobs. `config_file` is the path of the app's configuration, beside which
// its profile is. Returns NULL, or why it did not open, in words for the user (free it with
// ra_string_free): no browser is installed, or a job is using it.
char *ra_browser_open(const char *config_file, const char *address);

// Where the app whose folder is `folder` keeps what crates/protocol/src/app_files.rs calls `name`, such as
// "speech_models"; NULL for a name of none. No shell writes such a path itself. Free it with ra_string_free.
char *ra_place(const char *name, const char *folder);

// The folder of the user's app. Free it with ra_string_free.
char *ra_home(void);

// The words of the app are data, one file a language (crates/words/locales), and this library puts
// them together for itself and for the shell. In what a command is recorded by, compared by and told
// to others with, they are English; `show_confirm` and `show_question` carry beside their text the
// "words" it was made of, for ra_words, and every other text in a command is for the user to read.

// The words called `key` in `language`, one that ra_language gave. `values_json` is a JSON object of
// what is put into them by name, or NULL for none: each a text, a number, or words of their own as
// {"key": "...", "values": {...}}. Free it with ra_string_free.
char *ra_words(const char *key, const char *values_json, const char *language);

// The language the user is spoken to in: `setting` (the configuration's appearance.language, or NULL)
// when there are words in it, else the first of the system's preferred ones, a JSON array of tags such
// as ["zh-Hans-CN", "en-US"], there are words in, else "en". From then on the library itself speaks it
// in everything here that is for the user. Before the first call it is English. Free it with
// ra_string_free.
char *ra_language(const char *setting, const char *preferred_json);

typedef struct ra_sign_in ra_sign_in;

// Called from the sign-in's own thread with JSON tagged by "step", `json` valid only during the
// call: first {"step": "code", "user_code": "…", "verification_uri": "…"}, the code the user is to
// enter at that page; last {"step": "signed_in"} or {"step": "failed", "detail": "…", "kind": "…"},
// where `kind` is one of `model.test`'s (docs/code/bridge.md), "expired" when nobody entered the code
// in time. The callback must return quickly and must not call ra_sign_in_stop itself.
typedef void (*ra_sign_in_fn)(void *context, const uint8_t *json, size_t len);

// Starts signing in to a ChatGPT plan with a device code. It waits up to 15 minutes for the user
// to enter the code; then the sign-in goes into `secrets`, replacing what was there, and models
// refresh it there when it expires. `sign_in_server` is NULL for OpenAI's, or the address of a
// server on this machine that stands in for it. `secrets` is not NULL, and is copied. Returns
// NULL when no thread could be started for it.
ra_sign_in *ra_chatgpt_sign_in(const ra_secret_store *secrets, const char *sign_in_server,
                               ra_sign_in_fn progress, void *context);

// Stops the sign-in if it is still waiting, and frees it; call it once whatever the sign-in said
// last. No progress call is made after it returns.
void ra_sign_in_stop(ra_sign_in *sign_in);

// Signs out of the ChatGPT plan whose sign-in is in `secrets`: OpenAI is asked to revoke it, then
// it is removed from `secrets` whether or not OpenAI confirmed. Blocks until then, up to 30 s for
// each of the two revocations. `secrets` and `sign_in_server` are as for ra_chatgpt_sign_in.
// Returns NULL when all went well or nothing was kept; otherwise what to tell the user (free it
// with ra_string_free).
char *ra_chatgpt_sign_out(const ra_secret_store *secrets, const char *sign_in_server);

// Says where the ChatGPT sign-in is kept, so that ra_team_settings can say which models the plan
// gives ("models.sources"). `secrets` is copied, and what it points to lives as long as the process.
void ra_use_sign_in(const ra_secret_store *secrets);

// Checks the process policies' JavaScript runs in: `helper` is the path of ra-policy-engine.
// Starts and ends processes of it; posts nothing. Returns a JSON report (free it with
// ra_string_free).
char *ra_policy_selftest(const char *helper);

// The setup's connection test: one request of a few tokens to the model called `model` in
// `config_json` (the app's configuration file), with its key from the environment or, for a
// ChatGPT model, the sign-in kept in `secrets` (NULL: no sign-in). A small picture goes along to one
// on a server of the user's own that takes pictures; when that is refused, up to two more requests
// find out why. Blocks until the replies have ended or failed, each within the model's limits. Returns JSON (free it with ra_string_free):
// {"ok": true, "ms": 820}, or {"ok": false, "ms": 30, "reason": "…", "kind": "quota", "wait_s": 10524}
// with why, for the user: `kind` is "key", "signed_out", "quota", "unreachable", "busy", "no_model",
// "no_pictures", "context", "memory" or "other", and
// `wait_s`, only where the provider says it, in how many seconds a used-up limit is there again.
char *ra_check_model(const uint8_t *config_json, size_t config_len, const char *model,
                     const ra_secret_store *secrets);

// Speech to text on this machine (crates/speech): the models on offer, their files, and a model
// in memory. The files are kept in a folder the shell chooses, each under its catalog name, with
// ".part" after it while it downloads. ra_speech_models and ra_speech_choice do not start the
// engine or wait for a model that is loading: they answer in about a millisecond, on any thread.

// The setup bridge's `speech.models` answer (docs/code/bridge.md) for the languages the
// user speaks (`languages_json`, a JSON array such as ["zh", "en"]), with the files in
// `models_dir`: {"models": [...], "picks": {...}}, each model also with "bytes", "path",
// "downloaded" and "part_bytes" (what an earlier download left). Free it with ra_string_free.
char *ra_speech_models(const char *languages_json, const char *models_dir);

// The model the `local` voice engine runs for the configuration's `voice` section (`voice_json`,
// "{}" when there is none), on a system whose preferred languages are `system_languages_json` (a
// JSON array of tags such as "en-US", most preferred first): {"languages": [...], "model": {"id",
// "name", "bytes", "path", "downloaded", "part_bytes"}}, or with "model": null and "problem": "…"
// in words for the user. Free it with ra_string_free.
char *ra_speech_choice(const char *voice_json, const char *system_languages_json,
                       const char *models_dir);

typedef struct ra_speech_download ra_speech_download;

// Called from the download's own thread with JSON tagged by "step", `json` valid only during the
// call: {"step": "progress", "done": n, "total": n} at the start and after each megabyte, last
// {"step": "done", "path": "…"} or {"step": "failed", "detail": "…"} (in words for the user). The
// callback must return quickly and must not call ra_speech_download_stop itself.
typedef void (*ra_speech_download_fn)(void *context, const uint8_t *json, size_t len);

// Starts downloading the file of the offered model `model_id` into `models_dir`, going on from a
// part left by an earlier download; the whole file is checked against the catalog's SHA-256
// before it takes its name. `server` is NULL for Hugging Face, or the address of a server on this
// machine that stands in for it. Returns NULL when the model is not on offer or no thread could
// be started for it.
ra_speech_download *ra_speech_download_start(const char *model_id, const char *models_dir,
                                             const char *server,
                                             ra_speech_download_fn progress, void *context);

// Stops the download if it still runs, keeping what came for the next one, and frees it; call it
// once whatever the download said last. No progress call is made after it returns.
void ra_speech_download_stop(ra_speech_download *download);

typedef struct ra_speech_model ra_speech_model;

// Loads the model file at `path`, which takes up to a second: call it off the main thread. It
// goes on warming the model up on a thread of its own for up to a few seconds more, and what
// ra_speech_transcribe is given meanwhile is written down after that. `language` is the language spoken as the user set it ("zh-CN"), or NULL to leave it to
// the model; `words_json` a JSON array of names the user says often, for a model that takes a
// hint, or NULL. Returns NULL when it cannot, with the reason in `*error` (free it with
// ra_string_free).
ra_speech_model *ra_speech_load(const char *path, const char *language, const char *words_json,
                                char **error);

// Writes down `count` samples, mono at 16 kHz, each from -1 to 1, and returns {"text": "…",
// "language": "…" or null} (the language it was told, else the one it heard), or NULL with the
// reason in `*error`. Blocks; a second call on the same model waits for the first.
char *ra_speech_transcribe(const ra_speech_model *model, const float *samples, size_t count,
                           char **error);

// Frees the model; no call on it may be under way.
void ra_speech_free(ra_speech_model *model);

void ra_string_free(char *string);

// Takes one question in UTF-8 JSON and returns {result} or {error}. Free it with ra_string_free.
//
// {config: PATH, method, params} reads and changes how the models of the configuration file at
// PATH work together: `team.…`, its two names in session.team and the files in
// `teams` beside it; a model of an account that a team has for the first time gets its entry in
// `models`. Nothing else of the file changes, and no key in it is read (docs/code/bridge.md, "How the
// models work together"). `kept.…` is about the policies that are kept, and `cli_agents.…` about the
// coding agents on this computer, one of which "cli_agents.check" starts once.
//
// The same with "models.…" reads and changes the models a user adds in Settings, entries of the
// file's `models` ("Models of the user's own" there). It takes and gives no key, only the name of
// the environment variable one belongs in: "models.variable" says which before "models.save", and
// `unused` which no model asks for any more. "models.served" asks the server at the address it is
// given for its models, and blocks up to ten seconds.
//
// "models.sources", "models.catalogue" and "models.show" are about the accounts there are and which of their
// models stand in the menus ("Where models come from" there): an account is there when its key is in the
// environment ({method: "models.keys", params: {}} is asked of no file and names the variables) or, for
// ChatGPT's, its sign-in where ra_use_sign_in said. "models.ask" asks the accounts for their lists, up to
// twenty seconds each; nothing else here uses the network.
//
// {method: "models.known", params: {models: [entries of `models`]}} is asked of no file: {known: {name: {prices,
// prices_from, pictures, pictures_from, list_date}}}. `prices` is dollars per million tokens, as an
// entry has them, or null when nobody says: the session's budget then counts the model only when
// its provider reports what a reply cost. `pictures` is whether it takes them, or null. The two
// `_from` say who says so: `entry` (the user's own), `family` (what the app keeps of a family of
// models) or `list` (the shipped copy of models.dev's list, made on `list_date`).
char *ra_team_settings(const uint8_t *json, size_t len);

// The setup's and the settings' pages (docs/code/bridge.md): the library answers what they ask,
// here as on every other system (crates/shell/src/pages.rs), but for what only the shell can do.

// Hands the library a text, `text` valid only during the call.
typedef void (*ra_text_fn)(void *out, const uint8_t *text, size_t len);

// Where the shell keeps the models' keys and the ChatGPT sign-in, each under a name. The library calls
// these from any thread, also from within ra_pages_answer, and what is behind `context` lives as long as
// the process; all are required. Each returns true when it did as asked, and false when the place
// refused, after it handed `say` why, in words for the user.
typedef struct ra_key_store {
    void *context;
    // Hands `say` an empty text when something is kept under `name`, without reading it: a system may
    // ask the user before that. Says nothing when nothing is.
    bool (*has)(void *context, const char *name, void *out, ra_text_fn say);
    // Hands `say` what is kept, and says nothing when nothing is.
    bool (*load)(void *context, const char *name, void *out, ra_text_fn say);
    // Keeps `value` in place of what was kept.
    bool (*save)(void *context, const char *name, const uint8_t *value, size_t len,
                 void *out, ra_text_fn say);
    // Removes what is kept; true also when nothing was.
    bool (*remove)(void *context, const char *name, void *out, ra_text_fn say);
} ra_key_store;

typedef struct ra_pages ra_pages;

// `json` is what does not change while the app runs:
// {"system": "mac", "version": the app's, "folder": its folder (ra_place says what is where in it), "sign_in": the name the ChatGPT sign-in is kept under, "examples": the folder
//  of the teams that come with the app, "hotkeys": [["start", "shift+command+space"], ["stop", null], ...],
//  those of this system where the configuration names none, each with its keys or without any, "hears": {"languages": ["zh-Hans-CN", ...], the system's, "whisper":
//  the model WhisperKit runs where the configuration names none}}.
// `keys` is copied, and is where the sign-in is from now on, as with ra_use_sign_in. Returns NULL when the
// JSON is not that. ra_pages_answer may be called from any thread, several at a time.
ra_pages *ra_pages_new(const uint8_t *json, size_t len, const ra_key_store *keys);

// Answers one request, {"method", "params"} as the page sent it, in JSON (free it with ra_string_free):
//  {"result": ...}, with "next_session": true beside it when what it changed reaches a session only when
//   one starts;
//  {"error": {"code", "message", "words"}}: `message` is for the user, in their language, and `words` what
//   it is made of, for ra_words;
//  {"shell": true} for a method that is the system's own, with what the library knows of it: "path", the
//   file to show (files.reveal, history.give, history.export, configuration.export), or "page", the address to open
//   (keys.openPage).
// Some ask a server or run a file of the user's, and take seconds.
// The app itself asks what it needs to know here too: docs/code/bridge.md, "Asked by the app itself".
char *ra_pages_answer(const ra_pages *pages, const uint8_t *request, size_t len);

// No call on it may be under way.
void ra_pages_free(ra_pages *pages);

// ---- carrying out an action ----

// The executor, the same on every system: which way an action is done, what is asked first, how it is posted
// and what is reported (realtime-agent-core/crates/shell/src/executor.rs). The shell gives what only its
// system can. One for a session.
typedef struct ra_executor ra_executor;

// The system under it. What is behind `context` is asked from the executor's own thread and, for an event,
// the pointer and the clock, from any thread that calls ra_executor_tell or ra_executor_close too, and
// lives until ra_executor_free has returned.
typedef struct ra_executor_system {
    void *context;
    // The session's clock, in microseconds.
    uint64_t (*now_us)(void *context);
    // Asks or tells the shell something, JSON at `what`, valid only during the call; one of the below. The
    // answer is given with ra_executor_answer before this returns, or not at all where there is none or it is
    // not known. Points are [x, y] and rects {x, y, w, h} on the screen. A control is a number of the shell's
    // own, which holds until the next "begin".
    //
    //  {"tell": event}                         an event for ra_event: how an action went, or what is asked first
    //  {"wrong": why}                          what the configuration adds to the rules cannot be read
    //
    //  {"do": "begin"}                         the next action begins
    //  {"do": "post", "event": {name: …}, "held": ["shift", …]}      an event, with the modifiers it carries:
    //      move {at}, drag {at, button}, button_down and button_up {at, button, click}, scroll {at, dx, dy} in
    //      lines, key_down, key_up and system_key {key}, text {text}. The answer is why the system refused it
    //  {"read": "pointer"}                     where it is, in any case
    //
    // What lies under an action, for the judgement before it. What the control is, is {app, app_id, role,
    // closes_window, is_menu, is_other, name, placeholder} (`Control` in crates/shell/src/risk.rs).
    //  {"read": "control", at}, "focus", "default_button"            what the control is
    //  {"read": "keyboard"}                    the control that has the keyboard, by its number
    //  {"read": "keeps_keyboard", control}     whether it has it still
    //  {"read": "written"}                     the text in what has the keyboard
    //  {"read": "unsaved", at or null}         whether the window there, or with the keyboard, has changes
    //  {"read": "selection", at or null}       {names, count}: what a key, or the menu's item there, deletes
    //  {"read": "windows", at}                 [{pid, app_id, may_let_through, covers_display}], from the front
    //  {"read": "window", at}                  a window's number
    //  {"read": "front"}                       [pid, window or null]
    //  {"read": "has_keyboard", pid}           the window of that app that has the keyboard, by the app
    //
    // Doing it on the control itself. A control that is found is {"Ok": number} or {"Err": miss}, a miss
    // "no_answer" or {"other": why}; what became of a request is "done", {"refused": why} or "no_answer".
    //  {"read": "find", listed, pid, at}       the control of that app that the frame listed so
    //  {"read": "out_of_sight", role, name, at, pid, window, visible}    the one scrolled out of view
    //  {"read": "in_sight", control, visible}  whether it is seen
    //  {"read": "value", control}              {"on": bool}, "mixed" or {"text": …}
    //  {"do": "press" | "focus" | "scroll_into_view", control}       what became of it
    //  {"read": "page", control}               a number for what scrolls it a page nearer
    //  {"do": "scroll_page", page}             what became of it
    //
    //  {"read": "file", target, app}           {path, within: [the app's name, its id]}: the file that an open
    //                                          names, for the question before it
    //  {"do": "open", target, app, prefer, window}   {"Ok": the id of the app it opened in, or null} or {"Err": why}
    void (*ask)(void *context, const uint8_t *what, size_t len, void *answer);
} ra_executor_system;

void ra_executor_answer(void *answer, const uint8_t *json, size_t len);

// `session`: the one that what breaks in its work ends; NULL for none. `config` is the configuration file; one
// that does not read leaves the usual rules. `parts` is what does not change while it runs:
// {"keys": {name: the system's number}, "system_keys": [names of those the computer itself takes],
//  "never": [{"held": {ctrl, alt, shift, cmd}, "key": name, "does": what it does}, …]}, the last what an action
// never presses. `system` is copied. NULL never comes but for a fault of the library's own.
ra_executor *ra_executor_new(const ra_session *session, const uint8_t *config, size_t config_len,
                             const uint8_t *parts, size_t parts_len, const ra_executor_system *system);

// From any thread; it does not wait for what it is told to do. One of
//  {"command": a command of ra_command_fn's}: "post", "judge", "type_more", "press", "abort", "release", "allow" or
//   "show_confirm";
//  {"controls": {pid, window, items, secure}}: the front window's controls as the newest frame has them
//   (`Element`), by which every action from here on is judged; null where none were read;
//  {"landing": {excluded, allowed}}: the apps an action may land in, from here on;
//  {"yes": action_id}: the user said yes to the question about it.
// Returns false when the JSON is none of them; nothing happens then.
bool ra_executor_tell(const ra_executor *executor, const uint8_t *json, size_t len);

// Ends its work: the action at work stops and is reported, and what is down is let go of. Returns when that is
// done; what it is told afterwards posts nothing.
void ra_executor_close(const ra_executor *executor);

// No call on it may be under way.
void ra_executor_free(ra_executor *executor);

// ---- how the user is heard ----

// Whether the user is speaking, told from the microphone's samples. For one thread at a time.
typedef struct ra_detector ra_detector;

// `cancels`: it is the app, and not the system, that takes its own voice out of what the microphone hears.
ra_detector *ra_detector_new(bool cancels);
// The next samples, at 16 kHz, and how loud the app itself has been playing since the last call, from 0
// to 1. Each change goes to `changes`, which has `room` for that many: true when the user started to
// speak, false when they stopped. Returns how many there were.
size_t ra_detector_process(ra_detector *detector, const int16_t *samples, size_t count, float played,
                           bool *changes, size_t room);
void ra_detector_free(ra_detector *detector);

// What a press to talk does. For one thread at a time.
typedef struct ra_presses ra_presses;

// `mode`: 0 hold, 1 tap, 2 either.
ra_presses *ra_presses_new(uint8_t mode);
// `source`: 0 the key, 1 the figure's bubble, 2 the figure itself, 3 a phone. `live`: 0 it is off, 1 it is on,
// 2 it is on and muted. Both return what is to be done: 0 nothing, 1 begin to listen, 2 end that, 3 mute
// Live, 4 unmute it.
uint8_t ra_presses_down(ra_presses *presses, uint8_t source, uint64_t at_us, uint8_t live);
uint8_t ra_presses_up(ra_presses *presses, uint8_t source, uint64_t at_us);
// Listening ended by itself, or never began.
void ra_presses_ended(ra_presses *presses);
// Whether letting go now would end it.
bool ra_presses_holding(const ra_presses *presses, uint64_t at_us);
void ra_presses_free(ra_presses *presses);

// ---- the small windows ----

// When and where the small windows are, by the rules of every system
// (realtime-agent-core/crates/shell/src/overlay.rs, whose names the JSON here has): the card with its buttons, the
// figure on it, the blue cursor and the text field. One for a session, or for the figure beside the setup. Places are on the desktop that all
// displays share, from the main display's top-left corner, y downward. Times are on one clock of the shell's.
// The windows are told and asked on one thread; ra_overlay_takes may be called from any.
typedef struct ra_overlay ra_overlay;

// `setup` (`Setup`): {"appearance": the configuration's, "put": what was kept of the figure's place, or null,
// "figure": "used", "column": true, "double_click_us": 500000, "beside": null}; once the setup is done "beside"
// is the frame of its window, which the figure comes in beside, and nothing else is there. NULL never comes but
// for a fault of the program's own.
ra_overlay *ra_overlay_new(const uint8_t *setup, size_t len);
// Something happened (`Happens`), or with a `len` of 0 only time has passed:
//   {"display": {whole, free, scale}} or {"display": null}      rects are {x, y, w, h}
//   {"step": a step as the core sent it}, {"live": "listening"}, {"talk": true}
//   {"question": true}, {"driver": true}     on the card
//   {"card_size": [width, height]}           `card.size`
//   {"room": what `avatar.balloon` has}
//   "closed", "reopened"                     the card's result
//   {"hidden": true}, {"dragged": [x, y]}    the figure
//   {"field": true}                          the text field opens
// Returns how they stand (`Stands`); free it with ra_string_free. NULL only for a fault of the program's own:
// then they stand as before. When the time is `until_us` of it, tell that time has passed.
char *ra_overlay_tell(const ra_overlay *overlay, const uint8_t *happens, size_t len, uint64_t now_us);
// The pointer is there, `pressed` with a button of the mouse down: to be told as often as
// `figure.looks_every_ms` says. Returns a sum of
//   1  the figure's window takes clicks now, and else lets them through
//   2  its page is to be told of the pointer (`avatar.pointer`): x and y are in `told`, which has room for two
//   4  and that it is on what takes clicks
//   8  the user moved the figure: ask how all of them stand
//  16  the user let go of it: `figure.put` is to be kept
uint8_t ra_overlay_pointer(const ra_overlay *overlay, double x, double y, bool pressed, double *told);
// The mouse went down there, on the card or on Stop. False when it is not meant for Stop.
bool ra_overlay_press(const ra_overlay *overlay, double x, double y, uint64_t now_us);
// Whether a click there is the figure's now.
bool ra_overlay_takes(const ra_overlay *overlay, double x, double y);
// What the card's line says now that this text came, {"id", "text", "append"} as the core's `show` has it;
// free it with ra_string_free. NULL for one that a task's steps carry to the card already.
char *ra_overlay_line(const ra_overlay *overlay, const uint8_t *text, size_t len);
// No call on it may be under way.
void ra_overlay_free(ra_overlay *overlay);

#endif
