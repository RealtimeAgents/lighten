"""The words of the real tasks as speech: said by the Mac's own voices into files, which the app under
test hears in place of its microphone (its launch argument `--microphone-from`), and what the app
made of them, from its records. Nothing is played and nothing of the room is heard.
"""

from __future__ import annotations

import difflib
import re
import tempfile
import unicodedata
import wave
from pathlib import Path

import mac
from mac import Trouble

# The Mac's voice for each language of the tasks' words: `say -v '?'` lists those there are.
VOICES = {"ja": "Kyoko", "zh-TW": "Meijia", "zh-CN": "Tingting", "en": "Samantha"}
RATE = 16000
# A person presses the key, speaks, and lets go a moment after.
SILENCE_S = 0.3
# The engines of `voice.engine` that write the words down on this Mac, at no cost. No engine named: "local".
FREE = ("local", "apple", "whisper")
ARGUMENT = "--microphone-from"


def language(words):
    """Which of VOICES reads these words, by their script."""
    if re.search("[\u3041-\u30ff]", words):
        return "ja"
    han = "".join(re.findall("[\u4e00-\u9fff]", words))
    try:
        # The character set of simplified Chinese has none of the traditional forms.
        han.encode("gb2312")
    except UnicodeEncodeError:
        return "zh-TW"
    return "zh-CN" if han else "en"


def say(words, file):
    """The words said into `file`, a WAV that is there whole or not at all; the seconds it takes."""
    voice = VOICES[language(words)]
    with tempfile.TemporaryDirectory() as folder:
        spoken = Path(folder) / "spoken.wav"
        mac.run("/usr/bin/say", "-v", voice, "-o", str(spoken), "--data-format=LEI16@%d" % RATE, words, seconds=60)
        try:
            with wave.open(str(spoken), "rb") as sound:
                form, frames = sound.getparams(), sound.readframes(sound.getnframes())
        except (OSError, EOFError, wave.Error):
            raise Trouble("the voice %s said nothing" % voice)
    silence = bytes(int(SILENCE_S * form.framerate) * form.sampwidth * form.nchannels)
    part = file.with_suffix(".part")
    with wave.open(str(part), "wb") as sound:
        sound.setparams(form)
        sound.writeframes(silence + frames + silence)
    part.replace(file)
    return form.nframes / form.framerate + 2 * SILENCE_S


def missing(settings, words):
    """Why these words cannot be spoken to the app, or None. `settings`: the configuration's `voice`."""
    engine = settings.get("engine", "local")
    if engine not in FREE:
        return "voice.engine is \"%s\": the tests speak only to an engine that costs nothing (%s)" % (engine, ", ".join(FREE))
    there = {re.split(r"\s{2,}", line)[0] for line in mac.run("/usr/bin/say", "-v", "?").splitlines()}
    gone = sorted({VOICES[language(one)] for one in words} - there)
    if gone:
        return "the voice %s is not on this Mac (System Settings, Accessibility, Spoken Content)" % " and ".join(gone)
    if not mac.takes(ARGUMENT):
        return "this version of the app does not know %s" % ARGUMENT
    return None


# What was heard


def heard(rows):
    """What the app made of each hold of its talk key, from all rows of a session's records: its
    words, or None, and why there are none."""
    found, words = [], None
    for row in rows:
        if (row.get("kind") == "task" and row.get("event") in ("start", "user")) or row.get("kind") == "instant":
            words = row.get("text")
        message = row.get("message") or {}
        if row.get("kind") == "shell" and message.get("code") == "utterance_times":
            _, no_text, why = message.get("detail", "").partition("no_text=")
            found.append((None, why) if no_text else (words, "" if words else "written down, and given to no task"))
            words = None
    return found


def units(text):
    """The words of a text, and its characters where a script has no spaces; no case, no marks."""
    return re.findall(r"[a-z0-9]+|[^\W_]", unicodedata.normalize("NFKC", text).lower())


def joined(some):
    return re.sub(r"(?<![a-z0-9]) | (?![a-z0-9])", "", " ".join(some)) or "(nothing)"


def differences(said, heard):
    """Where what was heard is not what was said: ["said → heard"]."""
    a, b = units(said), units(heard)
    parts = difflib.SequenceMatcher(None, a, b, autojunk=False).get_opcodes()
    return ["%s → %s" % (joined(a[i:j]), joined(b[k:l])) for what, i, j, k, l in parts if what != "equal"]


def told(said, heard, most=5):
    """What a result says of it: `said` are the words in turn, `heard` what `heard` found for them."""
    lines = []
    for at, words in enumerate(said, 1):
        text, why = heard[at - 1] if at <= len(heard) else (None, "not in the records")
        other = differences(words, text) if text is not None else ["nothing (%s)" % why]
        if other:
            lines.append("%d: %s%s" % (at, ", ".join(other[:most]), " and %d more" % (len(other) - most) if len(other) > most else ""))
    return "heard differently: " + "; ".join(lines) if lines else "heard as said"
