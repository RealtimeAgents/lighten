#!/usr/bin/env python3
"""Models that cost nothing, to try a file with: each answers with the next turn of a script of its
own, whatever it is shown, and with the last one again and again. Start it again for another run.

    models.py [PORT]

The script of the model `worker` is worker.txt beside this file: what it writes, with `---` on a
line of its own between two turns. It speaks OpenAI's Chat Completions on 127.0.0.1:8123.
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

#: How long each thinks before it answers.
SECONDS = 0.7
asked = {}


class Models(BaseHTTPRequestHandler):
    def do_POST(self):
        try:
            self.answer()
        except BrokenPipeError:
            print("(nobody waits for that any more)", flush=True)

    def answer(self):
        request = json.loads(self.rfile.read(int(self.headers["content-length"])))
        name = request["model"]
        turns = Path(__file__).with_name(f"{name}.txt").read_text().split("\n---\n")
        turn = turns[min(asked.get(name, 0), len(turns) - 1)].strip() + "\n"
        asked[name] = asked.get(name, 0) + 1
        said = request["messages"][-1]["content"]
        if isinstance(said, list):
            said = " ".join(part.get("text", "[picture]") for part in said)
        print(f"{name} was asked: ...{said[-300:]}\n{name} answers: {turn}", flush=True)
        time.sleep(SECONDS)
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        usage = {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
        for delta, finish in ({"role": "assistant", "content": turn}, None), ({}, "stop"):
            chunk = {
                "id": "fake", "object": "chat.completion.chunk", "created": 0, "model": name,
                "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
                "usage": usage if finish else None,
            }  # fmt: skip
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")

    def do_HEAD(self):
        self.send_error(404)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8123
    ThreadingHTTPServer(("127.0.0.1", port), Models).serve_forever()
