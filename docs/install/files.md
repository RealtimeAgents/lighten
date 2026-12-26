# Where things are

Everything the app keeps is in one folder of its own:

| | |
| --- | --- |
| Mac | `~/Library/Application Support/Lighten/` |
| Windows | `%APPDATA%\Lighten\` |
| Linux | `~/.config/lighten/`, or `$XDG_CONFIG_HOME/lighten/` |

It has three parts. The first is what makes the app yours, and is all you need on another computer.

## `config/`: yours

| | |
| --- | --- |
| `config.json` | The configuration: models, limits, voice, hot keys, looks. Settings writes it; the app makes the first one |
| `teams/` | How the models work together, which the **Team** page writes, and your own teams in Python |
| `tools/` | The policies you kept, and the tools that models made for them |
| `memory.jsonl` | What is remembered of you, a line each |

Nothing in here is a path of your computer, but for one you picked or wrote there yourself.

### Take it to another computer

1. **Settings > Advanced > Export configuration…** makes one zip file of `config/` and shows it.
2. On the other computer, **Import configuration…** takes that file. It says what is in it, and which
   servers its models are at, before anything changes.
3. Sign in there, or paste your keys: they are never in the file.

What was on that computer is kept in `data/config-before/`, a folder for each import with its day and time. To go
back, quit the app and put that folder in the place of `config/`. A Python team that came along runs once you
have allowed it there too. What you picked by its path on one computer, such as a figure of your own or
another browser, stays behind; teams, tools and memories go along wherever you keep them.

What protects a computer is its own and no file changes it: the Safety page, the budget, MCP, the terminal, the
iPhone and the command-line agents. To the apps that are hidden from the models a file can only add. A key or a sign-in of yours goes to
no server that it did not go to before. Still, the models in a file from somebody else may be at a server of theirs,
which then gets your screenshots, so import only from people you trust.

## The keys

The keys and the ChatGPT sign-in are in your login keychain on a Mac, in the Credential Manager on Windows and in the
keyring on Linux. With `"secrets": "file"` in the configuration a Mac has them in `secrets.json`, in the app's folder itself.

## `data/`: stays on this computer

| | |
| --- | --- |
| `sessions/` | The records of what was done. `records_dir` in the configuration names another folder: a name alone is one in `data/`, a whole path is one anywhere |
| `models/` | The speech models |
| `browser/` | The background browser's own profile, with what you signed in to there: other programs of yours can read it |
| `spent.json` | What was spent today and this month |
| `model-lists.json` | Which models your accounts said they have |
| `setup.json` | How far the setup is |
| `avatar-place.json` | Where you put the figure |
| `config-before/` | The configurations that gave way to an imported one |
| `exported/` | The configuration as you last exported it |
| `looked-at/` | A file you chose to import, until you said yes |
| `mcp/mcp.sock` | Where other programs reach the app, while **MCP server** is on (Mac) |
| `updates/` | A newer version, while it is fetched |
| `Lighten-previous.app` | The version before the last update (Mac) |
| `permissions.json` | What macOS lets the app do, for the tasks in `realtime-agent-mac/acceptance` (Mac) |
| `acting.lock` | Held by the one copy of the app that acts (Mac) |
| `WebView2/` | What the web view keeps for itself, for an app started with `--folder` (Windows, Linux) |

The **Storage** page of Settings says how much room the records and the speech models take.

For whoever changes the code: `realtime-agent-core/crates/protocol/src/app_files.rs` names every one of these, and
nothing else does. A new file goes into that list and into this page.
