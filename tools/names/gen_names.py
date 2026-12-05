#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Offline generator of packs/<pack>/locales/game.<lang>.toml (game names by id).

Reads the game ids a pack uses, asks the XIVAPI v2 batch endpoint for their names in en, fr, de and ja at a pinned
version key, and writes one TOML file per language. The engine itself never calls the network (docs/design/06-i18n.md
section 6); this tool runs by hand, from a developer machine.

Sources of ids (nothing is guessed; an id that is not written in the pack is not looked up):
  ids.toml     [action] *                  -> Action
  phases/*/hud_timeline.toml  aid, alt     -> Action
               [status.*] id / ids         -> Status (0 = "no game id", skipped)
               [npc.*] name_id             -> BNpcName (0 = unknown, skipped)
               [misc] NAME_*               -> BNpcName (convention: a NAME_ key holds a NameID, e.g. NAME_SAFE_CLONE)
  pack.toml    territory                   -> TerritoryType, and the PlaceName row it points to
  party.toml   [role.*] job = "WAR"        -> ClassJob (the row whose English Abbreviation matches)
Pack "common" (shared interface names) also takes every ClassJob row (ids 1..99 that have a name) and the player actions
declared by `[[action]]` in packs/*/pack.toml (id -> Action, status -> Status), the ids of the interface icons.

Requests: GET https://v2.xivapi.com/api/sheet/<Sheet>?rows=a,b,c&language=<l>&fields=<F>&limit=500&version=<key>
(batches of at most 500 ids; docs/tech/i18n-sources.md 4.4 and 6.2). A 404 on a batch means one row is missing: the
batch is redone row by row and the missing ids are logged. An empty name for a language is left out of that
language's file (the engine then reads game.en.toml, 06 section 6.2); an id with no English name is left out of all
files and logged. The client name is generic and no request carries anything but ids and field names.

Usage:
  python tools/names/gen_names.py packs/tea packs/common [--langs en,fr,de,ja] [--version-key KEY] [--dry-run]
"""
from __future__ import annotations

import argparse
import datetime
import json
import re
import sys
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

API = "https://v2.xivapi.com/api"
# 7.58x1, the version of i18n-sources.md (2026-12-01); never "latest": the file must be reproducible.
DEFAULT_VERSION_KEY = "a6763f1ad063eb10"
DEFAULT_LANGS = ["en", "fr", "de", "ja"]
USER_AGENT = "xivsim-names-generator/1.0"
BATCH = 500
PAUSE_S = 0.6  # polite pacing between requests

# sheet -> field read for the name (i18n-sources.md 6.2)
FIELD = {
    "Action": "Name",
    "Status": "Name",
    "BNpcName": "Singular",
    "PlaceName": "Name",
    "ContentFinderCondition": "Name",
    "ClassJob": "Name",
    "TerritoryType": "PlaceName.Name",
}


def load_toml(path: Path) -> dict:
    if not path.is_file():
        return {}
    with path.open("rb") as f:
        return tomllib.load(f)


def pack_ids(pack: Path) -> dict[str, set[int]]:
    """Ids by sheet, from the files of one pack (ClassJob is resolved later: abbreviations are returned under '_jobs')."""
    out: dict[str, set[int]] = {}
    add = lambda sheet, i: out.setdefault(sheet, set()).add(int(i))
    ids = load_toml(pack / "ids.toml")
    for v in ids.get("action", {}).values():
        if isinstance(v, int) and v > 0:
            add("Action", v)
    for st in ids.get("status", {}).values():
        for v in ([st["id"]] if "id" in st else []) + list(st.get("ids", [])):
            if isinstance(v, int) and v > 0:
                add("Status", v)
    for npc in ids.get("npc", {}).values():
        if isinstance(npc.get("name_id"), int) and npc["name_id"] > 0:
            add("BNpcName", npc["name_id"])
    for k, v in ids.get("misc", {}).items():
        if k.startswith("NAME_") and isinstance(v, int) and v > 0:
            add("BNpcName", v)
    # phases/*/hud_timeline.toml: the HUD Timeline rows are named by game Action id (aid and alt)
    for f in sorted(pack.glob("phases/*/hud_timeline.toml")):
        for row in load_toml(f).get("row", []):
            for v in [row.get("aid", 0)] + list(row.get("alt", [])):
                if isinstance(v, int) and v > 0:
                    add("Action", v)
    manifest = load_toml(pack / "pack.toml")
    terr =manifest.get("pack", {}).get("territory", manifest.get("territory"))
    if isinstance(terr, int) and terr > 0:
        add("TerritoryType", terr)
    party = load_toml(pack / "party.toml")
    jobs = {r["job"] for r in party.get("role", {}).values() if isinstance(r, dict) and r.get("job")}
    if jobs:
        out["_jobs"] = jobs  # type: ignore[assignment]
    if pack.name == "common":
        out["_alljobs"] = True  # type: ignore[assignment]
        for other in sorted(pack.parent.glob("*/pack.toml")):
            for a in load_toml(other).get("action", []):
                if isinstance(a, dict):
                    if isinstance(a.get("id"), int) and a["id"] > 0:
                        add("Action", a["id"])
                    if isinstance(a.get("status"), int) and a["status"] > 0:
                        add("Status", a["status"])
    return out


class Client:
    def __init__(self, version_key: str, pause: float = PAUSE_S):
        self.version_key = version_key
        self.pause = pause
        self.requests = 0
        self.log: list[str] = []

    def get(self, path: str, params: dict[str, str]) -> tuple[int, dict]:
        params = dict(params, version=self.version_key)
        url = f"{API}/{path}?{urllib.parse.urlencode(params, safe=',.')}"
        if self.requests:
            time.sleep(self.pause)
        self.requests += 1
        req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
        for attempt in range(4):
            try:
                with urllib.request.urlopen(req, timeout=60) as r:
                    return r.status, json.loads(r.read().decode("utf-8"))
            except urllib.error.HTTPError as e:
                body = e.read().decode("utf-8", "replace")
                if e.code == 404:
                    return 404, {"message": body}
                if e.code in (429, 500, 502, 503, 504) and attempt < 3:
                    time.sleep(2 * (attempt + 1))
                    continue
                raise RuntimeError(f"HTTP {e.code} for {url}: {body[:200]}") from e
            except urllib.error.URLError as e:
                if attempt < 3:
                    time.sleep(2 * (attempt + 1))
                    continue
                raise RuntimeError(f"network error for {url}: {e}") from e
        raise RuntimeError("unreachable")

    def rows(self, sheet: str, ids: list[int], lang: str, fields: str) -> dict[int, dict]:
        """row_id -> fields, for the ids that exist. A 404 batch is redone row by row (the missing ids are logged)."""
        found: dict[int, dict] = {}
        for i in range(0, len(ids), BATCH):
            chunk = ids[i : i + BATCH]
            params = {"rows": ",".join(map(str, chunk)), "language": lang, "fields": fields, "limit": str(BATCH)}
            code, body = self.get(f"sheet/{sheet}", params)
            if code == 200:
                for r in body.get("rows", []):
                    found[r["row_id"]] = r["fields"]
                if len(body.get("rows", [])) < len(chunk):
                    self.log.append(f"{sheet}: {len(chunk) - len(body.get('rows', []))} row(s) not returned in a batch of {len(chunk)}")
                continue
            for one in chunk:
                code, body = self.get(f"sheet/{sheet}/{one}", {"language": lang, "fields": fields})
                if code == 200:
                    found[one] = body["fields"]
                else:
                    self.log.append(f"{sheet}#{one}: 404 ({lang})")
        return found


GRAMMAR_TAG = re.compile(r"\[[a-z]\]")


def display_bnpc_name(lang: str, raw: str) -> str:
    """BNpcName.Singular is stored as grammar data, not as the shown text: an all-lowercase name is capitalized by the game's
    text engine (en: each word, "living liquid" -> "Living Liquid"; fr/de: first letter), and the German tags `[a]` mark an
    adjective whose ending the game adds from the sentence. We drop the tags (the German adjective then has no ending: OPEN,
    docs/tech/strats-and-names.md section 3) and apply the capitalization. A name that already has capitals is kept."""
    s = GRAMMAR_TAG.sub("", raw).strip()
    if lang == "en" and s == s.lower():
        return " ".join(w[:1].upper() + w[1:] for w in s.split(" "))
    return s[:1].upper() + s[1:]


def name_of(sheet: str, fields: dict, lang: str = "en") -> tuple[str, int | None]:
    """(name, PlaceName row for a TerritoryType)."""
    if sheet == "TerritoryType":
        pn = fields.get("PlaceName") or {}
        return (pn.get("fields", {}).get("Name") or "").strip(), pn.get("row_id")
    name = (fields.get(FIELD[sheet]) or "").strip()
    if sheet == "BNpcName" and name:
        name = display_bnpc_name(lang, name)
    return name, None


def toml_str(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)


def resolve_jobs(client: Client, abbreviations: set[str]) -> dict[str, int]:
    rows = client.rows("ClassJob", list(range(0, 100)), "en", "Abbreviation")
    return {abbr: rid for rid, f in rows.items() if (abbr := f.get("Abbreviation")) in abbreviations}


def generate(pack: Path, langs: list[str], client: Client, dry_run: bool) -> dict:
    ids = pack_ids(pack)
    jobs = ids.pop("_jobs", set())  # type: ignore[arg-type]
    all_jobs = bool(ids.pop("_alljobs", False))
    if all_jobs:
        ids.setdefault("ClassJob", set()).update(range(1, 50))
    report = {"pack": str(pack), "ids": {k: len(v) for k, v in ids.items()}, "jobs": sorted(jobs), "files": []}
    if not ids and not jobs:
        report["note"] = "no game id in this pack"
        return report
    if dry_run:
        report["ids_detail"] = {k: sorted(v) for k, v in ids.items()}
        return report
    if jobs:
        job_ids = resolve_jobs(client, jobs)  # type: ignore[arg-type]
        for abbr in sorted(jobs - set(job_ids)):  # type: ignore[operator]
            client.log.append(f"ClassJob: no row with Abbreviation {abbr!r}")
        ids.setdefault("ClassJob", set()).update(job_ids.values())
        report["job_rows"] = job_ids
    # names[lang][sheet][id]
    names: dict[str, dict[str, dict[int, str]]] = {l: {} for l in langs}
    place_rows: set[int] = set()
    for lang in langs:
        for sheet in sorted(ids):
            got = client.rows(sheet, sorted(ids[sheet]), lang, FIELD[sheet])
            for rid, f in got.items():
                n, place = name_of(sheet, f, lang)
                if n:
                    names[lang].setdefault(sheet, {})[rid] = n
                    if sheet == "TerritoryType" and place:
                        names[lang].setdefault("PlaceName", {})[place] = n
                        place_rows.add(place)
    today = datetime.date.today().isoformat()
    for lang in langs:
        lines = [
            f"# Generated by tools/names/gen_names.py from https://v2.xivapi.com/api (version key {client.version_key}), {today}.",
            "# Only the ids used by this pack. Do not edit by hand. An id with no name in this language is left out:",
            "# the engine reads game.en.toml for it (docs/design/06-i18n.md section 6.2).",
            "[meta]",
            'source = "xivapi-v2"',
            f'version_key = "{client.version_key}"',
            f'lang = "{lang}"',
            "",
        ]
        for sheet in ["Action", "Status", "BNpcName", "PlaceName", "ContentFinderCondition", "ClassJob", "TerritoryType"]:
            tab = names[lang].get(sheet)
            if not tab:
                continue
            lines.append(f"[{sheet}]")
            for rid in sorted(tab):
                lines.append(f"{rid} = {toml_str(tab[rid])}")
            lines.append("")
        out = pack / "locales" / f"game.{lang}.toml"
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text("\n".join(lines), encoding="utf-8", newline="\n")
        report["files"].append({"file": str(out), "names": sum(len(t) for t in names[lang].values())})
    # ids that have no English name: not in any file
    for sheet, wanted in ids.items():
        have = set(names.get("en", {}).get(sheet, {}))
        for rid in sorted(wanted - have):
            client.log.append(f"{sheet}#{rid}: no English name, left out")
    return report


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("packs", nargs="+", type=Path, help="pack directories (packs/tea, packs/common)")
    ap.add_argument("--langs", default=",".join(DEFAULT_LANGS))
    ap.add_argument("--version-key", default=DEFAULT_VERSION_KEY, help="XIVAPI version key (never 'latest')")
    ap.add_argument("--dry-run", action="store_true", help="print the ids found in the packs, make no request")
    ap.add_argument("--pause", type=float, default=PAUSE_S, help="seconds between requests")
    a = ap.parse_args(argv)
    if a.version_key == "latest":
        ap.error("--version-key latest would make the files irreproducible; use a key of GET /api/version")
    langs = [l.strip() for l in a.langs.split(",") if l.strip()]
    bad = [l for l in langs if l not in DEFAULT_LANGS]
    if bad:
        ap.error(f"language(s) {bad}: XIVAPI v2 serves only {DEFAULT_LANGS}")
    client = Client(a.version_key, a.pause)
    code = 0
    for pack in a.packs:
        try:
            rep = generate(pack, langs, client, a.dry_run)
        except RuntimeError as e:
            print(f"error: {pack}: {e}", file=sys.stderr)
            code = 1
            continue
        print(json.dumps(rep, ensure_ascii=False, indent=1))
    for line in client.log:
        print(f"log: {line}", file=sys.stderr)
    print(f"{client.requests} request(s), version key {a.version_key}", file=sys.stderr)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
