# Installing Lighten on a Mac

Lighten is a menu-bar app for the Mac. You give it a task by typing or by talking; it looks
at the screen and uses the mouse and keyboard to do it, with a language model you choose. It needs
macOS 13 or later, and a package made for your kind of Mac: Apple silicon (M1 or later) or Intel.

## Install

1. Open `Lighten-<version>-<your kind of Mac>.dmg`.
2. Drag **Lighten** onto **Applications**.
3. Eject the disk image, then open Lighten from your Applications folder.
4. The setup opens, about two minutes: what macOS has to allow, the account it uses, the languages you
   speak and the model that writes down what you say, Live if you want it, and a first task on your own
   desktop. Quit in the middle, and it goes on there the next
   time.

### The first time you open it

A released package is signed with an Apple Developer ID and notarized by Apple: macOS says once that
the app was downloaded from the internet; click **Open**.

A package somebody made without a Developer ID (below) is signed only with a local identity, a
certificate made on the Mac that built it. On any other Mac, macOS will not open it at first. To allow
it, once:

1. Open the app. macOS says it cannot be opened; close that message.
2. Go to **System Settings > Privacy & Security**, scroll down to **Security**, and click
   **Open Anyway** next to Lighten, then confirm when macOS asks.

### A new version

Once a day the app asks GitHub whether there is a newer version, and tells you in its menu: **Update to
0.1.1…**, above **Quit**. That opens **General** in Settings, where you see what is new and click **Update**.
The app downloads the new version, looks whether it is signed by the same developer, waits until no task
runs, and opens again as the new one. Your settings, keys and permissions stay. **Check now** there asks at
once, and with **Check for updates automatically** off it asks only then.

The version before is kept in `~/Library/Application Support/Lighten/data/`, as `Lighten-previous.app`, until
the next update. To go back to it, quit the app, delete it from your Applications folder, move this one there
and name it **Lighten**.

The app cannot replace itself when you built it from the source, when it is in a folder that you may not
change, or when you opened it from the disk image: then the button opens the download page. Quit the app and
drag the new one to where the old one is, **Replace**. Keep one copy only: a build
from the source is in the `Applications` folder of your home folder, a package goes into the Mac's own,
and two copies share their settings and permissions. If the app opens at login, turn that off in the
old copy before you move it to another folder, and on again in the new one.

macOS keeps what you allowed for as long as each new version is signed with the same identity. From a
build signed with a local identity to a released one it changes, once: the switches in System Settings
still look on, and do nothing. Choose the first row of the menu under the lightning bolt, **Turn On
Screen Recording…**, and then **Turn On Accessibility…**: the app clears the old entry, and macOS asks
again.

## Permissions

The setup has all three on one page, each with a button: macOS then shows a question of its own, whose
**Open System Settings** leads to the switch; on macOS 27.3 it is another way (below). For the microphone
its **Allow** is enough, and without one you can go on and type. Settings' **General** page has the same, and the menu under
the lightning bolt begins with one that is missing. All three are in **System Settings > Privacy &
Security**:

| Permission | Why |
|---|---|
| **Screen Recording** | to see the screen. Once it is on, macOS asks to quit and reopen the app: click **Quit & Reopen**, and the setup goes on where it was. After **Later** the app opens again by itself. |
| **Accessibility** | to move the mouse and type, and to notice when you use them yourself. |
| **Microphone** | only to talk to it: with the talk key (Control-Shift-Space) or in Live. |

The first is called **Screen & System Audio Recording** since macOS 15. The second has another name on
macOS 27: **Device Control and Data Access** up to 27.2, and **System & App Protection Override** from
27.3 on, where the app has no switch in the list and you add it:

1. Click **+** under the list and choose **Lighten** under **Recently Requested** (or **Choose
   App…**, in your Applications folder).
2. Click **Override System Protections**, the grey button. The blue one, **Choose Apps**, is not enough: the
   app can then click nowhere, though the list has it.
3. Click **OK** on each of the five lines, then **Allow System & App Protection Override**, and give your
   password. macOS shows these warnings for every app that clicks for you: they say what such an app
   could do.

What you allowed before an update to macOS 27 stays allowed. The page that is called **Accessibility**
there now is for screen readers and the like.

**Speech Recognition** is asked for on the **Voice** page; only **Apple's own** among the ways
to be heard needs it. The app is ready once the first two are on, and lives in the menu bar as a lightning
bolt: give it a task with **New Task…** in its menu or with Shift-Command-Space. What you
allowed is kept across updates (**A new version**, above).

While the app runs, Activity Monitor shows a second `RealtimeAgent` process. It does nothing until the
app crashes or is killed: then it lets go of the keys and mouse buttons the agent was holding, and
ends. It ends with the app in any case.

## Your model key

The app works with your ChatGPT plan, for which you sign in, or with a key of Gemini, OpenAI, Claude,
OpenRouter, DeepSeek or Vercel's AI Gateway, or with a custom server.
The setup asks which. A key is tried once before it is kept. A Gemini key without billing works too, with
Gemini Helium, which costs nothing then and is enough for a few tasks a day (Google allowed 20 requests a day in
December 2026); by [Google's terms](https://aistudio.google.com/docs/pricing) what is sent with such a
key, screenshots too, may be used to improve its products.
To add one later, choose **Settings…** in the menu, click **Add key…** beside the provider on
its **Models** page, paste the key and click **Save**; to replace one, click **Change…** and
**Replace key…** there. It goes into your login keychain, never into a file unless you choose one
(below). Settings opens on that page by itself when a model has no key. When macOS asks whether
Lighten may use the key, choose **Always Allow** (not **Allow**, which asks again at every
start). In a build without a Developer ID it asks again once after each new version.

With a ChatGPT plan instead of a key: click **Sign in** beside **ChatGPT** on that page, **Copy**
the code it shows, then **Open the page**, sign in there and paste the code. The sign-in is kept
in your login keychain. A model in `config.json` uses it when its entry says `"provider": "chatgpt"` and names no
`api_key_env`, for example
`{"name": "plan", "provider": "chatgpt", "base_url": "https://chatgpt.com/backend-api/codex", "model": "gpt-6.2-sol", "limits": {"first_ms": 20000, "idle_ms": 20000, "total_ms": 60000}}`.
Use it in place of the other models, or save their keys too: a session needs every model it lists.

### Keeping the keys in a file instead

A build signed with the local identity is asked again after every rebuild before it may read the
keychain, once for each key and once for the ChatGPT sign-in. To keep them in a file only you can
read instead, as the Codex CLI keeps its sign-in in `~/.codex/auth.json`:

1. Add `"secrets": "file"` to the configuration, `config/config.json` in the app's folder (as a member of the outer object, for example right
   after its opening `{`), then quit the app.
2. Open the app. It moves each key, and the ChatGPT sign-in, into
   `~/Library/Application Support/Lighten/secrets.json` the first time it needs it; macOS may ask once more for
   each. Settings then says that the keys are kept there, and saves new ones there.

The file is made with mode 0600 and replaced whole at each change. The app refuses one that another
user owns or that others can read or change, or one in a folder others can change, and says how to
fix it (`chmod 600 …`). `"secrets": "keychain"`, or no `secrets` at all, keeps them in the keychain.

## Where things are

Everything is in `~/Library/Application Support/Lighten/`: what is yours in `config/`, what stays on
this Mac in `data/`. [Where things are](files.md) has all of it, and how you take your configuration to another
computer. More about some:

- `config/config.json`, the configuration: models, budget for a day, voice engine, where the keys are
  kept. The app writes a default the first time a session starts.
  Under `safety.ask_first` it takes more words and apps to ask about before a click or Return, for
  a language or an app the app does not know, for example
  `{"words": {"sv": {"ask": ["skicka", "radera"]}}, "apps": {"chat": ["org.example.chat"]}}`;
  the app's own are in `realtime-agent-core/crates/shell/data/ask-first.json`, which has the same shape. Of a language whose
  verb comes last, as in Japanese and Korean, a word counts where a name ends with it: `verb_last` says once for the
  language what else may follow it (`ends`), what ties it to another (`joins`), and behind what it does not count
  (`never_after`, and `not_after` for one word); `not_before` is for the other languages. In a web page Return
  asks first in a field for writing a message, which is told by its name: `message` in the same
  lists has how such names begin ("Type a message"), `not_message` those that only look like it
  ("Message Body" of a mail), and `message_alone` the names that many a form uses too, which count
  where the window has no other field to fill in. A field without a name is not recognized, and one
  whose name is in no list goes without a question: add it, for example
  `{"words": {"en": {"message": ["chat with"]}}}`. The question has the message in it where the field
  is seen to hold what the agent typed and nothing else, and then says so when the same text went out
  in the same window in the last ten minutes (`gate.same_text_ms`; 0: never). Where Return presses a
  dialog's default button, it asks as a click on that does. What you leave unanswered is asked twice
  at most and is then refused until you say or do something (`gate.questions`; 0: asked without end);
  after a no it is refused at once. A question about something else, as the next order or another
  recipient with the same button, is put to you all the same.
  More lists can be added to in the same way:
  - `session.instant`, short phrases that act at once without a model:
    `[{"show": "Scroll down", "line": "scroll X Y down 5", "phrases": {"de": ["nach unten"]}}]`
    (the app's own: `realtime-agent-core/crates/core/src/instant.json`).
  - `session.control_words`, what a model may call the kinds of controls when it names one, as in
    "the Send button", with the controls each word means and the articles of the language:
    `{"de": {"articles": ["der", "die", "das"], "kinds": [{"words": ["knopf"], "roles": ["button"]}]}}`
    (the app's own: `realtime-agent-core/crates/core/src/control-words.json`).
  - `safety.password_managers`, words in the name or bundle id of apps that hide the screen from
    the models while they are in front, and whose windows are left out of the picture while they show
    beside another app's: `["myvault"]`.
  - `voice.invented`, texts your speech model writes when nobody spoke: `["Untertitel von ..."]`.
- `secrets.json`, the keys and the ChatGPT sign-in, only when `config.json` says `"secrets": "file"`.
- `data/sessions/`, a record of every session, one file each (`session-<time>.jsonl`, one JSON object a
  line). `records_dir` in the configuration can put them elsewhere: a name alone is a folder in `data/`. When a session starts, those
  older than 30 days go (`records_keep_days`), then the oldest while all of them take more than
  10 GB (`records_max_mb`); 0 keeps them for ever. Nothing is written down while no task runs and Live
  is off, but for what was seen in the seconds before one begins. One that is still being written stays, and
  so does whatever else you put in the folder. Beside a session's records lies a short summary of its
  tasks, for the **History** page (`session-<time>-tasks.json`), which goes with them. What was typed into a password field is not in them,
  nor in the requests `save_requests` keeps: `[12 characters, a password]` stands wherever it was
  written, in your own words too. Everything else that was typed is there as it was. The app knows a
  password field by what macOS says of it; a password shown in an ordinary field is a text like any
  other. With `save_frames` on, the screenshots each
  action was decided and judged on are kept beside them, on this Mac only, and go with them.
  With `save_policy_steps` on, so is every single step of a policy,
  in at most 200 MB of its own (`policy_steps_max_mb`). The **Storage** page of Settings says how much room
  they take, sets how long they are kept and deletes them all.
- `data/models/`, the speech models. The default voice engine, `local`, runs one of them on this Mac
  through transcribe.cpp: the model `voice.local.model` names, or the one recommended for the
  languages you speak (`voice.languages`, by default your Mac's preferred languages with English; `zh` is
  Chinese written down in simplified characters, `zh-Hant` in traditional ones).
  The app downloads it from Hugging Face when it is not there, checks it against the list of models
  it ships with, and loads it in the background from launch; until then the talk key says how much
  has come. The setup's page of speech models has the room on the disk in view, and starts the download; the **Storage** page says how
  much room each takes and deletes those you do not use. `"engine": "whisper"`
  runs Whisper with WhisperKit instead: it reads
  `data/models/openai_whisper-large-v3-v20240930_626MB`, the folder of that name from
  huggingface.co/argmaxinc/whisperkit-coreml with the model's `tokenizer.json` in it, and does not
  download it. `"engine": "apple"` uses Apple's speech recognition, which needs nothing downloaded.

## Quit and uninstall

Quit with **Quit** in the menu under the lightning bolt. To remove the app:

1. Quit it and move `/Applications/Lighten.app` to the Trash.
2. Delete `~/Library/Application Support/Lighten/` (configuration, records and models). On
   the Mac that builds the app it also holds `signing-keychain.pass`; see
   `realtime-agent-mac/scripts/signing-identity.sh` before you delete that.
3. In **Keychain Access**, delete every entry named `io.github.realtimeagents.agent`: the keys you saved, the
   ChatGPT sign-in and the iPhone link's own key.
4. Remove the grants: `tccutil reset All io.github.realtimeagents.agent`, or remove Lighten
   from each list in **System Settings > Privacy & Security**.

## Build it from the source

The build needs Xcode, [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 22 and CMake.

```sh
git clone https://github.com/RealtimeAgents/lighten
cd lighten/realtime-agent-mac
scripts/bundle.sh --open
```

The app is then in the `Applications` folder of your home folder.

## Making the disk image

This needs a Mac with Xcode, [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 22 and CMake, and a
git checkout. The files named here are in its folder `realtime-agent-mac`.

`VERSION`, at the top of the repository, is the version of all the apps. It is changed by hand, before a release.
Run `scripts/package.sh`. It builds the app into a temporary folder (the app you have installed is
not touched) and writes `dist/Lighten-<version>-<kind of Mac>.dmg`. The app's build number is the
commit count of HEAD.

The image is for Macs with the processor of this one. With `RA_ARCH=x86_64` it is for Intel Macs, and with
`RA_ARCH=arm64` for those with Apple silicon. `scripts/package.sh "<path>/Lighten.app"` makes the
image of an app that is built, here or on another Mac, and leaves that app as it is.

### For other people's Macs

A release is signed with a Developer ID and notarized by Apple, the app and the image both. That takes a
membership in the Apple Developer Program, and two things made there once:

- a **Developer ID Application** certificate. Xcode makes it (Settings, Accounts, Manage Certificates)
  and keeps it in the login keychain. To sign over ssh, where that keychain is locked, put the
  certificate, Apple's intermediate for it
  ([Developer ID - G2](https://www.apple.com/certificateauthority/)), both `.cer`, and the private key,
  `.key`, into a folder only you can read; the first release puts them into a keychain of their own.
- an **App Store Connect API key** (Users and Access, Integrations), a file `AuthKey_<id>.p8`.

Say where they are in a file outside this repository, for example `~/.appstoreconnect/release.env`:

```sh
RA_SIGN_ID="Developer ID Application: <name> (<team>)"   # or RA_SIGN_DIR="<the folder>"
RA_NOTARY_KEY="$HOME/.appstoreconnect/private_keys/AuthKey_<id>.p8"
RA_NOTARY_KEY_ID=<id>
RA_NOTARY_ISSUER=<issuer>
```

Then, with or without a built app at the end:

```sh
RA_RELEASE="$HOME/.appstoreconnect/release.env" scripts/package.sh
```

It signs, sends the app and then the image to Apple, waits for both (a few minutes), staples Apple's
tickets to them, and ends with an error when Apple or macOS refuses one. `xcrun notarytool log <id>` with
the same key says why Apple did.

The app finds a new version among the releases of this repository on GitHub, on every system. For that
a release has the version as its tag, `v0.1.1`, is neither a draft nor a prerelease, and has the files under the
names that the `scripts/package.sh` of each system give them.

The app runs with Apple's hardened runtime, and `Resources/RealtimeAgent.entitlements` says what it
claims there: `com.apple.security.device.audio-input`, without which macOS keeps the microphone from it.
It needs no other. The app itself sends no Apple events, loads no libraries but the system's, and the
JavaScript engine of the policies interprets and writes no machine code. The policy engine and the
command `lighten` claim nothing. A program the app starts, Python or a command-line agent, runs
with its own signature; macOS holds the app responsible for it, so if it sends Apple events to other
apps (`osascript`), macOS refuses them.
