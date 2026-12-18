# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Generate `design/tokens.json` and `design/icons/` from the exported design system in `design/source/design-system/`.

Run from anywhere with `uv run --script scripts/design_tokens.py` after a new export of the design system, and commit
what it writes. `--check` writes nothing and fails if the committed files differ from what it would write (CI runs it).

The source keeps CSS values ("16px", "-0.03em", "cubic-bezier(...)", "rgba(...)"). The output has plain numbers in
logical pixels and milliseconds, colours as 8-digit hex, curves as four control points, so the Flutter theme generator
reads values without parsing CSS. `design/README.md` describes the format.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DESIGN = ROOT / "design"
SOURCE = DESIGN / "source" / "design-system"
SOURCE_TOKENS = SOURCE / "tokens.json"
SOURCE_INDEX = SOURCE / "design-system.json"
SOURCE_ICONS = SOURCE / "assets" / "Icons"
OUT_TOKENS = DESIGN / "tokens.json"
OUT_ICONS = DESIGN / "icons"

FORMAT_VERSION = 1

# Rules the brand book (`design/source/design-system/README.md`) states in prose rather than in tokens.json.
TABULAR_GROUPS = {"Numerals"}  # "Numerals always use tabular figures"
UPPERCASE_STYLES = {"overline"}  # "Sentence case everywhere except the overline style, which is uppercase"

HEX = re.compile(r"^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")
RGBA = re.compile(r"^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)$")
PX = re.compile(r"^(-?[0-9.]+)px$")
EM = re.compile(r"^(-?[0-9.]+)em$")
MS = re.compile(r"^([0-9.]+)ms$")
BEZIER = re.compile(r"^cubic-bezier\(\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*\)$")
SHADOW = re.compile(r"^(-?[0-9.]+)(?:px)?\s+(-?[0-9.]+)(?:px)?\s+([0-9.]+)(?:px)?(?:\s+(-?[0-9.]+)(?:px)?)?\s+(.+)$")


class SourceError(ValueError):
    pass


def number(value: float) -> int | float:
    """A whole number as an int, anything else rounded to 4 decimals, so the output is stable."""
    value = round(value, 4)
    return int(value) if value == int(value) else value


def color(value: str) -> str:
    """A CSS colour as lowercase `#rrggbbaa`."""
    value = value.strip()
    if m := HEX.match(value):
        digits = m.group(1).lower()
        return f"#{digits}ff" if len(digits) == 6 else f"#{digits}"
    if m := RGBA.match(value):
        r, g, b = (int(m.group(i)) for i in (1, 2, 3))
        a = float(m.group(4))
        if max(r, g, b) > 255 or not 0 <= a <= 1:
            raise SourceError(f"colour out of range: {value}")
        return f"#{r:02x}{g:02x}{b:02x}{round(a * 255):02x}"
    raise SourceError(f"not a hex or rgba() colour: {value}")


def match(pattern: re.Pattern[str], value: str, what: str) -> re.Match[str]:
    m = pattern.match(str(value).strip())
    if not m:
        raise SourceError(f"not {what}: {value}")
    return m


def px(value: str) -> int | float:
    return number(float(match(PX, value, "a px length").group(1)))


def ms(value: str) -> int:
    return int(float(match(MS, value, "a duration in ms").group(1)))


def themed(value: object, themes: list[str], convert) -> dict:
    if not isinstance(value, dict) or set(value) != set(themes):
        raise SourceError(f"expected one value per theme {themes}: {value}")
    return {theme: convert(value[theme]) for theme in themes}


def families(source: dict) -> dict:
    out = {}
    for key, stack in source.items():
        names = [n.strip().strip('"').strip("'") for n in stack.split(",")]
        names = [n for n in names if n]
        if not names:
            raise SourceError(f"empty font stack for {key}")
        out[key] = {"family": names[0], "fallbacks": names[1:]}
    return out


def text_style(style: dict, family: str, group: str) -> dict:
    size = px(style["fontSize"])
    line = px(style["lineHeight"])
    spacing = style.get("letterSpacing", "0em")
    em = float(match(EM, spacing, "a letter spacing in em").group(1)) if spacing != "0" else 0.0
    return {
        "family": family,
        "fontSize": size,
        "lineHeight": line,
        "height": number(line / size),
        "fontWeight": int(style["fontWeight"]),
        "letterSpacing": number(em * size),
        "tabularFigures": group in TABULAR_GROUPS,
        "uppercase": style["name"] in UPPERCASE_STYLES,
        "usage": style["usage"],
    }


def shadow(value: str) -> dict:
    m = match(SHADOW, value, "a box shadow")
    return {
        "x": number(float(m.group(1))),
        "y": number(float(m.group(2))),
        "blur": number(float(m.group(3))),
        "spread": number(float(m.group(4) or 0)),
        "color": color(m.group(5)),
    }


def scale(source: dict, family: str, convert) -> dict:
    out = {}
    for token in source[family]["tokens"]:
        if token["name"] in out:
            raise SourceError(f"duplicate {family} token {token['name']}")
        out[token["name"]] = {"value": convert(token["value"]), "usage": token["usage"]}
    return out


def build(source: dict, icon_names: list[str]) -> dict:
    themes = [t["id"] for t in source["color"]["themes"]]
    if not themes or themes[0] != "dark":
        raise SourceError("the dark theme must come first (Pulse is dark first)")

    colors = scale(source, "color", lambda v: themed(v, themes, color))
    fams = families(source["type"]["families"])
    styles = {}
    for group in source["type"]["groups"]:
        if group["family"] not in fams:
            raise SourceError(f"type group {group['name']} uses unknown family {group['family']}")
        for style in group["styles"]:
            if style["name"] in styles:
                raise SourceError(f"duplicate text style {style['name']}")
            styles[style["name"]] = text_style(style, group["family"], group["name"])

    def curve(value: str) -> list:
        return [number(float(g)) for g in match(BEZIER, value, "a cubic-bezier()").groups()]

    return {
        "name": source["name"],
        "format": FORMAT_VERSION,
        "generatedFrom": "design/source/design-system/tokens.json",
        "sourceVersion": source["version"],
        "themes": themes,
        "color": colors,
        "fontFamily": fams,
        "textStyle": styles,
        "spacing": scale(source, "spacing", px),
        "radius": scale(source, "radius", px),
        "shadow": scale(source, "shadow", lambda v: themed(v, themes, shadow)),
        "duration": scale(source, "duration", ms),
        "easing": scale(source, "easing", curve),
        "icon": {name.removesuffix(".svg"): {"file": f"icons/{name}"} for name in icon_names},
    }


def icon_order() -> list[str]:
    index = json.loads(SOURCE_INDEX.read_text(encoding="utf-8"))
    order = index["assetGroups"]["Icons"]["order"]
    on_disk = sorted(p.name for p in SOURCE_ICONS.glob("*.svg"))
    if sorted(order) != on_disk:
        raise SourceError(f"icon index {sorted(order)} does not match the files {on_disk}")
    return order


def expected() -> dict[Path, bytes]:
    icons = icon_order()
    tokens = build(json.loads(SOURCE_TOKENS.read_text(encoding="utf-8")), icons)
    files = {OUT_TOKENS: (json.dumps(tokens, indent=2, ensure_ascii=False) + "\n").encode()}
    for name in icons:
        files[OUT_ICONS / name] = (SOURCE_ICONS / name).read_bytes()
    return files


def main(argv: list[str]) -> int:
    check = argv == ["--check"]
    if argv and not check:
        print("usage: design_tokens.py [--check]", file=sys.stderr)
        return 2
    try:
        files = expected()
    except (OSError, KeyError, SourceError, json.JSONDecodeError) as e:
        print(f"design/source/design-system: {type(e).__name__}: {e}", file=sys.stderr)
        return 1

    stale = {p for p in OUT_ICONS.glob("*") if p not in files} if OUT_ICONS.is_dir() else set()
    differ = sorted(p for p, data in files.items() if not p.is_file() or p.read_bytes() != data)
    if check:
        problems = [f"{p.relative_to(ROOT)}: out of date" for p in differ]
        problems += [f"{p.relative_to(ROOT)}: not in the design system" for p in sorted(stale)]
        for problem in problems:
            print(problem, file=sys.stderr)
        if problems:
            print("Run `uv run --script scripts/design_tokens.py` and commit the result.", file=sys.stderr)
            return 1
        print(f"design/tokens.json and {len(files) - 1} icons are up to date.")
        return 0

    OUT_ICONS.mkdir(parents=True, exist_ok=True)
    for path in stale:
        path.unlink()
    for path in differ:
        path.write_bytes(files[path])
    print(f"Wrote {len(differ)} file(s), removed {len(stale)}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
