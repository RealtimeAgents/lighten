# Installing Lighten on Windows

Lighten sits beside the clock. You give it a task by typing or by talking; it looks at the
screen and uses the mouse and keyboard to do it, with a language model you choose. It needs
Windows 11, or Windows 10 of version 2004 or later, on an Intel or AMD processor (64 bit).

## Install

1. Unpack `Lighten-<version>.zip` where the app is to stay, for example in
   `%LOCALAPPDATA%\Programs`. Keep the files of the folder together.
2. Open **Lighten** in that folder. Its icon appears beside the clock (under the arrow
   there, until you drag it out), and the setup opens: the account it uses, the languages you speak and
   the model that writes down what you say, Live if you want it, and a first task on your own desktop.

For the Start menu, right-click **Lighten** and choose **Pin to Start**. **General** in
Settings opens the app at each login.

### The first time you open it

The app is not signed, so Windows may say **Windows protected your PC**: click **More info**, then
**Run anyway**. Where **Smart App Control** is on, Windows 11 opens no unsigned app at all.

The app's pages need Microsoft's **WebView2**. Windows 11 has it, and so has nearly every
Windows 10. If the app says that it is missing, get the Evergreen Runtime from
<https://developer.microsoft.com/microsoft-edge/webview2/>.

## What Windows allows

Windows does not ask before a desktop app sees the screen or uses the mouse and keyboard. Only the
microphone has a switch, for the talk key and Live: **Settings > Privacy & security > Microphone > Let
desktop apps access your microphone**. Where it is off, the setup has a page with a button that leads there.

Windows keeps the app out of two places, and it says so when a task meets one: the windows of a
program that runs as administrator (unless you run Lighten as administrator too), and the
lock screen and Windows' own administrator question.

## The avatar

Bolt stands in the corner of the screen, on the card while that is there. Click him to type a task,
hold him still to talk, drag him to where he is to stand, and right-click him for the icon's menu.
With the pointer on him, the bubbles of his menu come out beside him. Clicks go to what is under him
wherever nothing is drawn, and everywhere while a task runs. **Show Avatar** in the menu hides him
and brings him back; **Appearance** in Settings has the rest.

## Your model key

The app works with your ChatGPT plan, for which you sign in, or with a key of Gemini, OpenAI, Claude,
OpenRouter, DeepSeek or Vercel's AI Gateway, or with a custom server. The setup asks which, and tries a key once before it keeps it;
Settings' **Models** page takes another later. Keys are kept in the Windows Credential Manager, never in a file: `"secrets"`
of a configuration from a Mac has no meaning here. **Sign in to ChatGPT** uses a ChatGPT plan in
place of a key; the app goes on with it by itself once you have signed in. A Gemini key without billing works too, with
Gemini Helium, which costs nothing then and is enough for a few tasks a day (Google allowed 20 requests a day in
December 2026); by [Google's terms](https://aistudio.google.com/docs/pricing) what is sent with such a
key, screenshots too, may be used to improve its products.

## The keys

| Keys | |
|---|---|
| **Ctrl+Alt+Space** | type a task |
| **Ctrl+Shift+Space** | talk: hold it, or press it once to begin and once to end; while Live is on, mute it and let it hear you again |
| **Ctrl+Alt+Enter**, **Ctrl+Alt+Esc** | yes and no to a question |

Using the mouse or the keyboard yourself stops the agent too, and **Esc** twice stops it at once. A
task that is **Persistent** (the icon's menu, or Bolt's) pauses instead, and
goes on when you press **Continue** on the card. The arrow beside Stop on the card shows a task's steps
or hides them, and stops nothing. Settings' **General** page changes the first two keys, gives Stop and
the steps keys of their own if you want some, and says when another program holds one of them.

## Live

In **Live** you just talk: the microphone stays open, the model sees your screen, answers aloud and
does small things itself; what takes many steps it hands to the model that does your tasks. Speak
over its answer and it stops.

Turn it on with **Live** in the icon's menu. It needs a key for its model (a Gemini key, on the
**Models** page; with an OpenAI key, choose one of its voices on the **Team** page) and a microphone;
where one is missing, the menu says so under the greyed **Live**. The first time, a sheet says what is
sent, to whom and what it costs, in the prices the model's maker publishes. Bolt, or the card while he is
hidden, and the icon's tooltip show how it stands. With nothing said and nothing done for five minutes it
turns itself off.

It uses the microphone and the speakers chosen in Windows' **Settings > System > Sound**, and goes on
with the new ones when you plug in headphones. Without headphones it does not hear itself either:
Windows 11 takes its voice out of what the microphone hears where the sound driver can do that, and
the app does it anywhere else. For the first second of its first answer you cannot speak over it.
Turned off, the microphone is closed, and Windows' microphone sign goes out.

## Policies

For what moves too fast to click by hand, such as a game, a model can write a policy: a piece of code
that sees the screen and acts by itself, while the model looks on and makes it better. Turn on **Write code
policies** on Settings' **Policies** page first.

The card asks before one is written, and writes it when you say nothing, and asks once it is over
whether it is kept. What you have not decided waits for 30 days on Settings' **Policies** page, where those
that are kept are too. You may answer with the mouse: that does not stop the agent. Both questions can be
turned off there.

A policy reads numbers and words on the screen with the text reader that Windows has. There is one for
each language, and often only that of the first one is on the PC. For another, open **Terminal
(Admin)** and add it, here for Chinese:

```
Add-WindowsCapability -Online -Name Language.OCR~~~zh-CN~0.0.1.0
```

The language has to be in Windows' **Settings > Time & language > Language & region** as well.

## Where things are

In `%APPDATA%\Lighten`: what is yours in `config\`, what stays on this PC in `data\`.
[Where things are](files.md) has all of it, and how you take your configuration to another computer. More about some:

- `config\config.json`, the configuration, which Settings writes.
- `data\sessions\`, a record of every session. When a session starts, those older than 30 days go
  (`records_keep_days`), then the oldest while all of them take more than 10 GB
  (`records_max_mb`); 0 keeps them for ever. Nothing is written down while no task runs and Live is off. What was typed into a password field is not in them:
  `[12 characters, a password]` stands wherever it was written. Beside each lies a short summary of its
  tasks, for the **History** page, which goes with it. With `save_policy_steps` on, every
  single step of a policy is kept beside them, in at most 200 MB
  of its own (`policy_steps_max_mb`).
- `data\models\`, the speech models. Speech becomes text on this PC; the setup downloads the model that
  suits your languages. The **Storage** page of Settings says how much room each takes, and the records, and
  deletes what you do not want any more.
- `config\teams\`, how the models work together, which the **Team** page writes, and the teams in
  Python that you add there. Those need [Python](https://www.python.org/downloads/windows/) 3.9 or
  later, installed with **Add python.exe to PATH** ticked, and each runs only after your yes.
- `config\tools\`, what is kept of the [policies](#policies) that models write.

`%LOCALAPPDATA%\Lighten` holds what WebView2 keeps for itself.

## Update and uninstall

Once a day the app asks GitHub whether there is a newer version, and tells you in its menu: **Update to
0.1.1…**, above **Quit**. That opens **General** in Settings, where a button opens the download page. **Check
now** there asks at once, and with **Check for updates automatically** off it asks only then.

To update, choose **Quit Lighten** in its menu and put the new folder in the place of the
old one. Settings, keys and records stay.

To uninstall:

1. Sign out of ChatGPT in Settings if you signed in, turn **Open at login** off, and quit
   the app.
   If you added the command, take the folder `bin` of the app out of your `PATH` (**Edit environment variables
   for your account**, in the Start menu).
2. Delete its folder and the two named above.
3. In **Control Panel > Credential Manager > Windows Credentials**, remove the entries that end in
   `.Lighten`.

## In a terminal

`ra-desktop.exe`, in the same folder, does one task without the app's windows, with the same
settings and keys:

```
.\ra-desktop.exe --run-task "Open Notepad and write hello" --limit 120
```

It starts once the mouse and the keyboard have rested for 10 seconds, so that it takes none of your input. Where
nobody sits, such as in a test, `--at-once` leaves that out.

It works with the mouse and the keyboard as the app does, and only one of the two can at a time: quit
the app first, or give the task to it with the command below.

`.\ra-desktop.exe --self-test NAME` tries one thing this PC has to allow. Each test says first
what it does and for how long, and Ctrl+C ends it: `capture`, `controls`, `input`, `hooks`, `open`,
`windows`, `keys`, `microphone`, `live-sound`, `policy`. `live-sound` says a few sentences aloud, and
tells how much of them is left in what the microphone hears.

Both programs take `--folder FOLDER`, for a configuration of its own in place of the usual one:
`& '.\Lighten.exe' --folder C:\trial`. The keys are the usual ones, and such an app is not
started at login.

`lighten "open the report in Downloads"` gives the app that runs a task from a terminal and
shows it at work: **Advanced** in Settings adds the command. Claude Code, Codex and other agents can
work on this PC through the app too, once you let them there.

## Not in the Windows app yet

Other figures for the avatar than Bolt, the iPhone app, and Apple's or OpenAI's speech recognition.

## Making the zip

On Linux, in a git checkout: `realtime-agent-win/scripts/package.sh`. Its first lines say what it
needs. The version is what `VERSION` says, at the top of the repository.
