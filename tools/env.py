"""Loads <repo>/.env (KEY=VALUE lines, '#' comments, optional quotes) into os.environ.

A variable that is already set is never overwritten. Use: `import env` (tools/ on sys.path) or
`from env import load_env; load_env()`. The file is local (git-ignored); .env.example lists the variables.
"""
import os
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load_env(path=None):
    f = Path(path) if path else ROOT / ".env"
    if not f.is_file():
        return
    for line in f.read_text(encoding="utf-8").splitlines():
        m = re.match(r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$", line)
        if not m:
            continue
        k, v = m.groups()
        if len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
            v = v[1:-1]
        if v and not os.environ.get(k):
            os.environ[k] = v


def require(name, what):
    v = os.environ.get(name)
    if not v:
        raise SystemExit(f"{name} is not set ({what}). Copy .env.example to .env and fill it in.")
    return v


load_env()
