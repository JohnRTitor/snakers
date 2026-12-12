#!/usr/bin/env python3
"""Assert the generated dist CSS contains sentinels proving each pipeline
stage ran: the `@theme inline` token bridge (every colour token resolves
to its runtime var), Rust-source scanning (BTN/TOGGLE consts), shake
utility + keyframes, the `handheld-landscape` variant, index.html scanning
(a body-only class), and the Trunk asset wiring in dist/index.html.

Whitespace is stripped before matching so pretty-printed (dev) and
minified (release) output behave alike. Run after `trunk build`:
    python3 scripts/check-dist-css.py
"""
import glob
import re
import sys


def squash(text: str) -> str:
    return re.sub(r"\s+", "", text)


css_files = sorted(glob.glob("dist/*.css"))
if not css_files:
    sys.exit("no dist/*.css found - run `trunk build` first")
css = squash("".join(open(f, encoding="utf-8").read() for f in css_files))
html = open("dist/index.html", encoding="utf-8").read()

CHECKS = [
    (".bg-page{" in css and "background-color:var(--bg)" in css,
     "@theme inline: page token -> --bg"),
    (".bg-panel" in css and "background-color:var(--panel)" in css,
     "@theme inline: panel token -> --panel"),
    (".text-ink" in css and "color:var(--fg)" in css,
     "@theme inline: ink token -> --fg"),
    (".text-muted" in css and "color:var(--muted)" in css,
     "@theme inline: muted token -> --muted"),
    (".text-accent" in css and "color:var(--green)" in css,
     "@theme inline: accent token -> --green"),
    (".text-gold" in css and "color:var(--golden)" in css,
     "@theme inline: gold token -> --golden"),
    (".border-line" in css and "border-color:var(--border)" in css,
     "@theme inline: line token -> --border"),
    (".min-h-11{" in css,
     "BTN const scanned from src/**/*.rs"),
    (r".aria-pressed\:text-accent" in css,
     "TOGGLE const + aria-pressed variant generated"),
    (".animate-shake{" in css and "@keyframessnaker-shake" in css,
     "shake utility + @keyframes emitted"),
    (r".handheld-landscape\:hidden" in css
     and "orientation:landscape" in css
     and "max-height:820px" in css
     and "pointer:coarse" in css,
     "handheld-landscape custom variant emitted"),
    (".min-h-dvh{" in css,
     "index.html scanned (body-only class)"),
    ("stylesheet" in html and ".css" in html,
     "dist/index.html links the generated stylesheet"),
]

failed = [name for ok, name in CHECKS if not ok]
if failed:
    print("dist CSS check FAILED:", file=sys.stderr)
    for name in failed:
        print(f"  - {name}", file=sys.stderr)
    sys.exit(1)
print(f"dist CSS check passed ({len(css_files)} file(s), {len(CHECKS)} sentinels)")
