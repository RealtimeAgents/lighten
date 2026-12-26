#!/bin/zsh
# The acceptance of Lighten on this Mac: accept.sh list | prepare | run | report (docs/code/acceptance.md).
python="${0:A:h}/venv/bin/python"
[[ -x "$python" ]] || python=python3
exec /usr/bin/env "$python" -B "${0:A:h}/accept.py" "$@"
