#!/usr/bin/env python3
"""Bring up to date what the app ships of models' names and prices: `crates/model/prices.json`, a
small copy of the open list at models.dev (github.com/anomalyco/models.dev).

    tools/prices.py                 # asks models.dev for its list
    tools/prices.py --from api.json # reads a list downloaded before

The copy holds the providers in `PROVIDERS`, of each the models that write text or speak, and of
each model what the app reads: its name, its prices, whether it takes pictures or is talked with,
how much it can be told to think, and the day it came out. The app itself never asks models.dev for anything. To have another provider in the copy add its line here and run this.

Python 3.9 and its standard library only.
"""

from __future__ import annotations

import argparse
import datetime
import json
import urllib.request
from pathlib import Path

SOURCE = "https://models.dev/api.json"
COPY = Path(__file__).parent.parent / "crates" / "model" / "prices.json"

# models.dev's name of a provider, and what the address of its API begins with: an entry of the
# configuration is known for the provider's by its `base_url`.
PROVIDERS = {
    # First: of a model that several have the last one's name stays, and this one's are its own.
    "vercel": "ai-gateway.vercel.sh",
    "alibaba": "dashscope-intl.aliyuncs.com",
    "anthropic": "api.anthropic.com",
    "cerebras": "api.cerebras.ai",
    "deepinfra": "api.deepinfra.com",
    "deepseek": "api.deepseek.com",
    "fireworks-ai": "api.fireworks.ai",
    "google": "generativelanguage.googleapis.com",
    "groq": "api.groq.com",
    "huggingface": "router.huggingface.co",
    "minimax": "api.minimax.io",
    "mistral": "api.mistral.ai",
    "moonshotai": "api.moonshot.ai",
    "openai": "api.openai.com",
    "openrouter": "openrouter.ai",
    "togetherai": "api.together.xyz",
    "xai": "api.x.ai",
    # Not all of the host: what is under /api/coding is paid by a plan.
    "zai": "api.z.ai/api/paas",
}

ABOUT = (
    "What models are called and cost, in dollars per million tokens, whether they take pictures, "
    "and in which words they can be told how much to think (`efforts`): a copy of part of "
    "models.dev, made by tools/prices.py on the date below. Not edited by hand. An entry of "
    "`models` in the app's configuration that has `prices` or a `title` keeps its own."
)

# The name of a price here, and models.dev's.
PRICES = {
    "input": "input",
    "cached_input": "cache_read",
    "output": "output",
    "input_audio": "input_audio",
    "output_audio": "output_audio",
}


# The words for how much a model thinks that an entry of the configuration can have.
EFFORTS = ("none", "minimal", "low", "medium", "high", "xhigh", "max")


def row(model: dict) -> dict | None:
    """What is kept of a model, or None of one the app has no use for."""
    kinds = model["modalities"]
    if not {"text", "audio"} & set(kinds["output"]) or model.get("type") in (
        "embedding",
        "image",
        "reranking",
        "speech",
        "transcription",
        "video",
    ):
        return None
    cost = model.get("cost") or {}
    kept = {name: cost[theirs] for name, theirs in PRICES.items() if theirs in cost}
    name = model["name"].removesuffix(" (latest)")
    kept = {"name": name, **kept, "pictures": "image" in kinds["input"]}
    if "release_date" in model:
        kept["released"] = model["release_date"]
    if model.get("type") == "realtime":
        kept["live"] = True
    if model.get("reasoning") is False:
        kept["efforts"] = []
    for option in model.get("reasoning_options") or []:
        if option["type"] == "effort":
            kept["efforts"] = [word for word in option["values"] if word in EFFORTS]
    return kept


def text(listed: dict, date: str) -> str:
    """The copy, a model a line, so that what a new one changes can be read."""
    providers = []
    for name, address in PROVIDERS.items():
        models = {id: row(model) for id, model in sorted(listed[name]["models"].items())}
        lines = ",\n".join(
            f"        {json.dumps(id)}: {json.dumps(kept)}" for id, kept in models.items() if kept
        )
        providers.append(
            f'    {{"provider": {json.dumps(name)}, "address": {json.dumps(address)}, '
            f'"models": {{\n{lines}\n    }}}}'
        )
    return (
        f'{{\n  "about": {json.dumps(ABOUT)},\n  "source": {json.dumps(SOURCE)},\n'
        f'  "date": {json.dumps(date)},\n  "providers": [\n' + ",\n".join(providers) + "\n  ]\n}\n"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--from", dest="file", type=Path, help="a list downloaded before")
    parser.add_argument("--date", default=datetime.date.today().isoformat(), help="its date")
    options = parser.parse_args()
    if options.file:
        listed = json.loads(options.file.read_text())
    else:
        # Python's own name for itself is refused there.
        request = urllib.request.Request(SOURCE, headers={"User-Agent": "generic-client"})
        with urllib.request.urlopen(request, timeout=60) as answer:
            listed = json.load(answer)
    COPY.write_text(text(listed, options.date))
    print(f"{COPY}: {COPY.stat().st_size} bytes")


if __name__ == "__main__":
    main()
