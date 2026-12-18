#!/usr/bin/env python3
"""Sync the Linux app's copy of the client specs.

Reads the Hub interface specs and writes everything this repo derives from
them:

  data/spec/screens.json        every screen: id, title, route, archetype, phase,
                                who, purpose, Linux container, loads, elements,
                                actions, states, notes, platforms
  data/spec/status-semantics.json
  data/spec/themes.json         theme ids, names and swatches (SET-01)
  data/spec/SOURCE              where and at which revision these came from
  crates/substratal-hub/resources/theme/{light,dark}/*.css
  data/icons/                   the app icon set from linux/brand-assets
  crates/substratal-hub/resources/brand/*.svg

The specs are the source of truth ("if this package and the API spec
disagree, the spec wins"), so these files are never edited by hand.

Sources, in order of preference:
  --source URL   the published specs site (default
                 https://specs.substratalapps.com/spec/). Public; works in CI,
                 where the private specs repo can't be checked out.
  --specs DIR    a local copy: a folder holding 00-shared/ and linux/, or a
                 checkout of the specs repo (its specs/ folder, formerly
                 substratal-application-specs/).

  scripts/sync-specs.py [--source URL | --specs DIR] [--check]
"""

import argparse
import filecmp
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

HEADER = re.compile(r"^### ([A-Z]{3,4}-\d{2}[a-z]?) — (.+)$")
META = re.compile(r"\*\*(Domain|Route|Archetype|Phase):\*\* ([^·]+?)\s*(?:·|$)")


def split_row(line):
    cells = line.strip().strip("|").split("|")
    return [c.strip().replace("\\|", "|") for c in cells]


def parse_tables(lines):
    """Yield (header, rows) for every markdown table in lines."""
    i = 0
    while i < len(lines):
        if lines[i].startswith("|") and i + 1 < len(lines) and set(lines[i + 1].replace("|", "").strip()) <= set("-: "):
            header = split_row(lines[i])
            rows = []
            i += 2
            while i < len(lines) and lines[i].startswith("|"):
                rows.append(split_row(lines[i]))
                i += 1
            yield header, rows
        else:
            i += 1


def field(block, name):
    for line in block:
        m = re.match(rf"\*\*{re.escape(name)}:\*\* (.*)$", line.strip())
        if m:
            return m.group(1).strip()
    return None


def strip_code(s):
    return s.strip().strip("`").strip() if s else s


def parse_screens(path, platform_control_column):
    text = path.read_text(encoding="utf-8").splitlines()
    screens = []
    current = None
    domain_heading = None
    for line in text:
        if line.startswith("## ") and not line.startswith("### "):
            domain_heading = line[3:].strip()
            if current:
                screens.append(current)
                current = None
            continue
        m = HEADER.match(line)
        if m:
            if current:
                screens.append(current)
            current = {"id": m.group(1), "title": m.group(2).strip(), "section_heading": domain_heading, "_lines": []}
            continue
        if current is not None:
            current["_lines"].append(line)
    if current:
        screens.append(current)

    out = []
    for s in screens:
        block = s.pop("_lines")
        meta_line = next((l for l in block if l.startswith("**Domain:**")), "")
        meta = {k.lower(): strip_code(v) for k, v in META.findall(meta_line)}
        s.update({
            "domain": meta.get("domain", ""),
            "route": meta.get("route", ""),
            "archetype": meta.get("archetype", ""),
            "phase": meta.get("phase", ""),
            "who": field(block, "Who") or "",
            "purpose": field(block, "Purpose") or "",
            "loads": field(block, "Loads") or "",
            "states": field(block, "States") or "",
            "notes": field(block, "Notes") or "",
            "entry_points": field(block, "Entry points") or "",
        })
        container = next((l for l in block if "container:**" in l), None)
        s["container"] = container.split("container:**", 1)[1].strip() if container else ""
        s["elements"] = []
        s["actions"] = []
        for header, rows in parse_tables(block):
            h = [x.lower() for x in header]
            if h and h[0] == "element":
                for r in rows:
                    r = r + [""] * (len(header) - len(r))
                    if platform_control_column:
                        name, kind, control, data, rules = (r + [""] * 5)[:5]
                    else:
                        name, kind, data, rules = (r + [""] * 4)[:4]
                        control = ""
                    s["elements"].append({"name": name, "kind": kind, "control": control, "data": data, "rules": rules})
            elif h and h[0] == "action":
                for r in rows:
                    action, call, result = (r + [""] * 3)[:3]
                    s["actions"].append({"action": action, "call": strip_code(call), "result": result})
        s["platforms"] = ["web"] if "web only" in s["phase"].lower() else ["all"]
        out.append(s)
    return out


DEFAULT_SOURCE = "https://specs.substratalapps.com/spec/"
ICON_SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
BRAND_SVGS = ["lockup-horizontal.svg", "lockup-horizontal-on-dark.svg", "mark.svg", "mark-on-dark.svg"]
APP_ID = "com.substratalapps.Hub"


def _tls():
    # python.org builds on macOS ship without a CA bundle; fall back to
    # certifi or the system bundle so local runs work like CI.
    import ssl
    try:
        import certifi
        return ssl.create_default_context(cafile=certifi.where())
    except ImportError:
        pass
    for bundle in ("/etc/ssl/cert.pem", "/etc/ssl/certs/ca-certificates.crt"):
        if Path(bundle).exists():
            return ssl.create_default_context(cafile=bundle)
    return ssl.create_default_context()


TLS = _tls()


def fetch(url):
    req = urllib.request.Request(url, headers={"User-Agent": "substratalapps-linux sync-specs"})
    with urllib.request.urlopen(req, timeout=30, context=TLS) as r:
        return r.read()


def site_revision(source):
    """The specs commit the published site was built from ("Built … from <code>sha</code>")."""
    try:
        html = fetch(source.split("/spec/")[0] + "/help/index.html").decode("utf-8", "replace")
        m = re.search(r"Built (\d{4}-\d{2}-\d{2}) from <code>([0-9a-f]{7,40})</code>", html)
        if m:
            return m.group(2)
    except Exception:
        pass
    return "unknown"


def mirror_site(source, into):
    """Downloads the files this repo derives from into `into`, laid out like the specs package."""
    source = source.rstrip("/") + "/"
    files = ["linux/SCREENS.md", "00-shared/SCREEN-SPECS.md", "00-shared/status-semantics.json", "00-shared/themes/themes.json"]

    def get(rel):
        dest = into / rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        try:
            dest.write_bytes(fetch(source + rel))
        except Exception as e:
            sys.exit(f"sync-specs: couldn't fetch {source + rel}: {e}")

    for rel in files:
        get(rel)
    themes = json.loads((into / "00-shared/themes/themes.json").read_text(encoding="utf-8"))
    for t in themes["themes"]:
        get(f"linux/theme/{t['mode']}/{t['id']}.css")
    for svg in BRAND_SVGS:
        get(f"linux/brand-assets/svg/{svg}")
    icons = "linux/brand-assets/icons/hicolor"
    for n in ICON_SIZES:
        get(f"{icons}/{n}x{n}/apps/{APP_ID}.png")
    get(f"{icons}/scalable/apps/{APP_ID}.svg")
    get(f"{icons}/symbolic/apps/{APP_ID}-symbolic.svg")


def local_package(specs):
    """The folder holding 00-shared/ and linux/ in a local copy of the specs."""
    for cand in (specs, specs / "specs", specs / "substratal-application-specs"):
        if (cand / "00-shared").is_dir() and (cand / "linux").is_dir():
            return cand
    sys.exit(f"sync-specs: no specs package (00-shared/ and linux/) under {specs}")


def git_revision(path):
    try:
        return subprocess.check_output(["git", "-C", str(path), "rev-parse", "HEAD"], text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        return "unknown"


def build(pkg, dest, origin, revision):
    linux = pkg / "linux"
    shared = pkg / "00-shared"

    native = parse_screens(linux / "SCREENS.md", platform_control_column=True)
    native_ids = {s["id"] for s in native}
    # Screens the native apps skip (OPEN-QUESTIONS #27) only exist in the
    # shared file. Keep them so the shared help center can document them.
    shared_only = [s for s in parse_screens(shared / "SCREEN-SPECS.md", platform_control_column=False) if s["id"] not in native_ids]
    screens = native + shared_only

    (dest / "data/spec").mkdir(parents=True, exist_ok=True)
    doc = {"source": origin, "commit": revision, "screens": screens}
    (dest / "data/spec/screens.json").write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    shutil.copy(shared / "status-semantics.json", dest / "data/spec/status-semantics.json")
    themes = json.loads((shared / "themes/themes.json").read_text(encoding="utf-8"))
    slim = [{k: t[k] for k in ("id", "name", "mode", "default", "description")} | {"swatch": t["tokens"].get("accent")} for t in themes["themes"]]
    (dest / "data/spec/themes.json").write_text(json.dumps({"defaults": themes["defaults"], "themes": slim}, indent=1) + "\n", encoding="utf-8")
    (dest / "data/spec/SOURCE").write_text(f"{origin}@{revision}\n")

    theme_dest = dest / "crates/substratal-hub/resources/theme"
    for mode in ("light", "dark"):
        if (theme_dest / mode).exists():
            shutil.rmtree(theme_dest / mode)
        (theme_dest / mode).mkdir(parents=True, exist_ok=True)
        for css in sorted((linux / "theme" / mode).glob("*.css")):
            shutil.copy(css, theme_dest / mode / css.name)

    brand_dest = dest / "crates/substratal-hub/resources/brand"
    brand_dest.mkdir(parents=True, exist_ok=True)
    for svg in BRAND_SVGS:
        shutil.copy(linux / "brand-assets/svg" / svg, brand_dest / svg)

    icons_dest = dest / "data/icons"
    if icons_dest.exists():
        shutil.rmtree(icons_dest)
    shutil.copytree(linux / "brand-assets/icons", icons_dest)
    return len(native), len(shared_only)


def same_content(a, b):
    """True when two trees match, ignoring which specs revision they came from."""
    a, b = Path(a), Path(b)
    cmp = filecmp.dircmp(a, b, ignore=["SOURCE"])
    if cmp.left_only or cmp.right_only or cmp.funny_files:
        return False
    for f in cmp.diff_files:
        if f != "screens.json":
            return False
        strip = lambda p: {k: v for k, v in json.loads(p.read_text(encoding="utf-8")).items() if k not in ("commit", "source")}
        if strip(a / f) != strip(b / f):
            return False
    return all(same_content(a / d, b / d) for d in cmp.common_dirs)


OUTPUTS = ["data/spec", "data/icons", "crates/substratal-hub/resources/theme", "crates/substratal-hub/resources/brand"]


def main():
    ap = argparse.ArgumentParser()
    src = ap.add_mutually_exclusive_group()
    src.add_argument("--source", help=f"published specs site (default {DEFAULT_SOURCE})")
    src.add_argument("--specs", help="local copy of the specs (default $SPECS_DIR if set)")
    ap.add_argument("--check", action="store_true", help="fail if the committed files differ from the specs")
    args = ap.parse_args()
    local = args.specs or (None if args.source else os.environ.get("SPECS_DIR"))

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        if local:
            pkg = local_package(Path(local).resolve())
            origin, revision = str(pkg), git_revision(pkg)
        else:
            source = args.source or DEFAULT_SOURCE
            pkg = tmp / "pkg"
            mirror_site(source, pkg)
            origin, revision = source, site_revision(source)

        out = tmp / "out"
        native, web = build(pkg, out, origin, revision)
        stale = [o for o in OUTPUTS if not (ROOT / o).exists() or not same_content(ROOT / o, out / o)]
        if args.check:
            if stale:
                sys.exit("sync-specs: out of date with the specs: " + ", ".join(stale) + "\nRun scripts/sync-specs.py and commit.")
            print(f"sync-specs: up to date with {origin} ({revision[:7]})")
            return
        if not stale:
            print(f"sync-specs: already up to date with {origin} ({revision[:7]})")
            return
        for o in OUTPUTS:
            if (ROOT / o).exists():
                shutil.rmtree(ROOT / o)
            shutil.copytree(out / o, ROOT / o)
        print(f"sync-specs: {native} native screens + {web} web-only screens from {origin} ({revision[:7]}); updated {', '.join(stale)}")


if __name__ == "__main__":
    main()
