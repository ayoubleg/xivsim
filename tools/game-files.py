"""Writes packs/<layer>/game/files.json: the list of the game files of each layer (path relative to the layer, size) and a
version (hash of the list).

The browser build (web/index.html) reads this list to never ask for a file a layer does not have (no 404 round trips)
and to version its cache. Usage: python tools/game-files.py [layer ...]   (default: every pack with a game folder)
"""
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKS = ROOT / "packs"


def listing(layer):
    """Paths relative to the layer folder: `game/...` and the player exports `players/...` (both never in manifest.json)."""
    base = PACKS / layer
    out = {}
    for sub in ("game", "players"):
        for p in sorted((base / sub).rglob("*")):
            if p.is_file() and p.name != "files.json":
                out[p.relative_to(base).as_posix()] = p.stat().st_size
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    layers = args or [d.name for d in PACKS.iterdir() if (d / "game").is_dir() or (d / "players").is_dir()]
    for layer in layers:
        (PACKS / layer / "players").mkdir(exist_ok=True)
        files = listing(layer)
        h = hashlib.sha1()
        for p, s in files.items():
            h.update(f"{p}\0{s}\n".encode())
        doc = {"version": h.hexdigest()[:12], "files": [[p, s] for p, s in files.items()]}
        (PACKS / layer / "game" / "files.json").write_text(json.dumps(doc, separators=(",", ":")))
        print(f"{layer}/game/files.json: {len(files)} files, version {doc['version']}")


main()
