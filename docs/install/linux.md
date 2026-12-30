# Installing Lighten on Linux

This is a preview. Lighten sits in your desktop's panel. You give it a task by typing or by
talking; it looks at the screen and uses the mouse and keyboard to do it, with a language model you
choose.

It needs a session on **X11 (Xorg)**, on an Intel or AMD processor (64 bit). `echo $XDG_SESSION_TYPE` says
which one yours is; for `wayland`, see [Wayland](#wayland).

| Desktop | Session on X11 |
|---|---|
| Xfce, Cinnamon, MATE, LXQt, i3, Openbox | the usual one |
| Ubuntu 24.04 (GNOME) | at the login, the wheel in the corner: **Ubuntu on Xorg** |
| Ubuntu 25.10 and later (GNOME) | they have none: use Xubuntu, or install another desktop of the first row |
| Fedora with KDE | install `plasma-workspace-x11`, then **Plasma (X11)** at the login |
| Fedora Workstation (GNOME) | newer versions have none: use Fedora's Xfce or Cinnamon |

## Install

### Ubuntu 24.04 and later, Debian 13

```
sudo apt install ./lighten_<version>_amd64.deb
```

That brings what it needs. **Lighten** is then in the menu of your apps.

### Fedora and others

There is no package of their own yet. Install the libraries, and unpack the archive over the system:

```
sudo dnf install gtk3 webkit2gtk4.1 alsa-lib alsa-plugins-pulseaudio glib2 xdg-utils at-spi2-core gnome-keyring
sudo tar -C / --no-same-owner -xzf lighten-<version>.tar.gz
```

The archive made on Ubuntu 24.04 runs on systems with the C library 2.39 or later (`ldd --version`).

### The first time you open it

The setup opens: the account it uses, the languages you speak and the model that writes down what you
say, and a first task on your own desktop. Changing the microphone there takes `pactl` (Ubuntu's package
`pulseaudio-utils`); without it the desktop's sound settings do it. The app's icon is then in the panel; its menu has the same things as the pages. GNOME shows no
such icons without the extension **AppIndicator** (Ubuntu has it on): there, right-click **Lighten** in the menu of your apps for **Type a task**, **Stop** and **Quit**, and open it again for its
settings.

## What X11 allows

X11 lets every program see the whole screen and use the mouse and keyboard, and asks nobody. So does
Lighten. It sees your own use of the mouse and keyboard apart from its own: **click, turn the wheel or
press a key, and it stops at once.** That holds for a second person at a shared screen (VNC) too. Moving the
pointer alone stops it only while it needs the pointer itself.

Three limits of X11, so that you know them:

- A window that asks for your administrator password, and the lock screen, belong to other programs of
  yours: the app does nothing there, but nothing in X11 keeps a program out.
- The app leaves its own windows out of the pictures it takes. Where another program takes a picture of the
  screen, they are in it.
- The blue cursor, the small one and the big one, is drawn only where the desktop draws windows together
  (GNOME, KDE, Cinnamon, Xfce with **Display compositing** on; i3 and Openbox do so with a program such as
  picom). Without that you do not see where the agent points. It works the same otherwise, and the card has
  square corners.

It reads the names of buttons and fields through the desktop's accessibility bus (AT-SPI), which it turns
on for you. Programs that ran before may have to be started again before it can read them. Chrome, Edge and
apps like VS Code tell it only when they are started with `--force-renderer-accessibility`; without, it
works by what it sees. With the names it asks before what cannot be undone and blacks out password fields.
Password managers and the apps you choose are left out of the picture (**Safety** in Settings).

An app that you keep out of the picture is blacked out where it shows, also under a window that says it is seen
through. How faint a desktop draws its inactive windows by itself it tells nobody: with such a setting on, what
you keep out may shine through.

One Lighten works on a screen at a time: while the app runs, `ra-desktop --run-task` says so and does
nothing, and the other way round.

If the app crashes or is killed while it holds a key or a mouse button, a second small program of its own
(`lighten-app --let-go`) lets go of it.

## Your model key

The app works with your ChatGPT plan, for which you sign in, or with a key of Gemini, OpenAI, Claude,
OpenRouter, DeepSeek or Vercel's AI Gateway, or with a custom server. The setup asks which, and tries a key once before it keeps it; Settings' **Models**
page takes another later. Keys are kept in the desktop's keyring (GNOME Keyring or KDE Wallet), never in a
file. A desktop without one, such as a bare window manager, has to have `gnome-keyring` installed and
running. A Gemini key without billing works too, with
Gemini Helium, which costs nothing then and is enough for a few tasks a day (Google allowed 20 requests a day in
December 2026); by [Google's terms](https://aistudio.google.com/docs/pricing) what is sent with such a
key, screenshots too, may be used to improve its products.

## The keys

| Keys | |
|---|---|
| **Ctrl+Alt+Space** | type a task |
| **Ctrl+Shift+Space** | talk: hold it, or press it once to begin and once to end |
| **Ctrl+Alt+Enter**, **Ctrl+Alt+Esc** | yes and no to a question |

A click or a key of your own stops the agent too, and **Esc** twice stops it at once. A task
that is **Persistent** (the icon's menu) pauses instead, and goes on when
you press **Continue** on the card. The arrow beside Stop on the card shows a task's steps or hides them,
and stops nothing. Settings' **General** page changes the first two keys, gives Stop and the steps keys of
their own if you want some, and says when another program holds one of them.

## Where things are

In `~/.config/lighten` (or `$XDG_CONFIG_HOME/lighten`): what is yours in `config/`, what stays on
this computer in `data/`. [Where things are](files.md) has all of it, and how you take your configuration to another
computer. More about some:

- `config/config.json`, the configuration, which Settings writes.
- `data/sessions/`, a record of every session. When a session starts, those older than 30 days go
  (`records_keep_days`), then the oldest while all of them take more than 10 GB (`records_max_mb`); 0
  keeps them for ever. Nothing is written down while no task runs and Live is off. What was typed into a password field is not in them. Beside each lies a short summary
  of its tasks, for the **History** page, which goes with it. With `save_policy_steps` on,
  every single step of a policy is kept beside them, in at most
  200 MB of its own (`policy_steps_max_mb`).
- `data/models/`, the speech models, `config/teams/`, how the models work together and your own teams in Python
  (3.9 or later), and `config/tools/`, the policies you kept.

The **Storage** page of Settings says how much room the records and each speech model take, sets how long the
records are kept, and deletes what you do not want any more.

`~/.cache/lighten` holds what the web views keep for themselves. **Open at login**
in Settings writes `~/.config/autostart/lighten.desktop`.

## A new version

Once a day the app asks GitHub whether there is a newer version, and tells you in its menu: **Update to
0.1.1…**, above **Quit**. That opens **General** in Settings, where a button opens the download page. Quit the
app and install the new package as the first one, or unpack the new archive over the old. **Check now** there
asks at once, and with **Check for updates automatically** off it asks only then.

## Uninstall

To uninstall: sign out of ChatGPT in Settings if you signed in, turn **Open at login**
off, quit the app, `sudo apt remove lighten` (from the archive: `sudo rm -r /usr/lib/lighten /usr/share/doc/lighten
/usr/bin/lighten-app /usr/bin/ra-desktop /usr/share/applications/lighten.desktop
/usr/share/icons/hicolor/*/apps/lighten.png`), delete the folders above, and in the keyring's own
program (**Passwords and Keys**, **KWalletManager**) the entries of `Lighten`.

## In a terminal

`ra-desktop` does one task without the app's windows, with the same settings and keys:

```
ra-desktop --run-task "Open the text editor and write hello" --limit 120
```

It starts once the mouse and the keyboard have rested for 10 seconds, so that it takes none of your input. Where
nobody sits, such as in a test, `--at-once` leaves that out.

`ra-desktop --self-test NAME` tries one thing this computer has to allow. Each test says first what it does
and for how long, and Ctrl+C ends it: `capture`, `controls`, `input`, `hooks`, `policy`.

Both programs take `--folder FOLDER`, for a configuration of its own in place of the usual one.

## What has been tried

On a virtual screen with Ubuntu 24.04, X11, and the window managers of Xfce and Openbox: installing the
package, the setup's and Settings' windows, typed tasks, questions, stopping, the icon in Xfce's panel. **Not
tried yet**: a real computer, GNOME and KDE, several displays, a display with a scale, the talk key with a real
microphone, Fedora, Chrome and apps like VS Code.

## Not in the Linux app yet

- **Live**, the avatar, the iPhone app, and control through MCP: the menu and Settings do not offer them.
- Reading the text in a picture without a model: a policy that asks for numbers or words on the screen gets
  none, and an app that tells the accessibility bus nothing is worked by its picture alone.
- With an input method that composes (Pinyin, Kana) switched on, switch it to Latin letters before a task
  types: what the app types goes through it like your own keys.
- Displays with a scale of their own each: the app draws its windows at the first one's.

## Wayland

Under Wayland no program sees the screen, the other windows or the user's own keys by itself. The app says
so and does not start. What it would take, for whoever wants to add it: a module beside
`realtime-agent-linux/src/x11`, chosen in `settings::machine`, that gives the same five parts.

| Part (trait) | X11 has it from | Wayland would have it from |
|---|---|---|
| The picture (`Screen`) | the root window, XDamage | the portal `ScreenCast` and PipeWire; its question comes once with `persist_mode` 2 |
| The mouse and keyboard (`EventSink`, `KeyMap`) | XTEST | the portal `RemoteDesktop`, `ConnectToEIS` and libei (crate `reis`); it sends key numbers, so what no key types goes through the clipboard |
| The windows (`Desk`, `Under`) | EWMH | nothing common: `wlr-foreign-toplevel` or `ext-foreign-toplevel-list` without places, KWin's scripts, a GNOME extension |
| The user's own input (`Here::watch`) | XInput 2 raw events | nothing: libei does not tell of it. `InputCapture` takes it away from everybody, and `/dev/input` needs the group `input`. Without it the agent cannot stop when it is touched, which it must |
| The card over other windows | a window that is kept above; the big cursor's is of the type "notification" | `wlr-layer-shell`; GNOME has none |

The controls come through AT-SPI there too, but a window's places are from its own corner, and which corner
is on the screen the compositor does not say.

## Building it

Needed: Rust (`rustup` fetches the version that `realtime-agent-core/rust-toolchain.toml` names), Node.js 22 or
later, git, `dpkg-deb` (Fedora: `dpkg`), and

```
# Ubuntu 24.04
sudo apt install build-essential cmake pkg-config curl libgtk-3-dev libwebkit2gtk-4.1-dev libasound2-dev
# Fedora
sudo dnf install gcc-c++ cmake pkgconf-pkg-config curl gtk3-devel webkit2gtk4.1-devel alsa-lib-devel
```

Then, in a git checkout, `realtime-agent-linux/scripts/package.sh` makes the package and the archive in
`realtime-agent-linux/dist`. To try it without installing:

```
cd realtime-agent-ui && npm ci && npm run build && cd ..
(cd realtime-agent-core/crates/cli-agent/connectors && npm ci --omit=optional && npm run build)
cd realtime-agent-core && cargo build --release -p realtime-agent-linux --features app
cargo build --release -p ra-policy --bin ra-policy-engine
ln -s "$PWD/../realtime-agent-ui/dist" target/release/pages
ln -s "$PWD/examples/python/teams" target/release/examples
ln -s "$PWD/crates/cli-agent/connectors/dist" target/release/connectors
target/release/lighten-app
```

Without `--features app` only `ra-desktop` is built, which needs none of the desktop's libraries.
