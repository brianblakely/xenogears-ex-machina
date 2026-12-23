"""The glyphs of a language with a font of its own (tools/translations.py
FONT_PAGES): locale/<language>/font.txt from the /efont/ Unicode bitmap fonts'
12-pixel face.

    python3 -m tools.hanzi_font zh-Hans FONT.pcf.gz          # the characters its texts and subtitles use
    python3 -m tools.hanzi_font zh-Hans FONT.pcf.gz --all    # every character of GB2312, while translating

FONT.pcf.gz is f12.pcf.gz of efont-unicode 0.4.2 (nixpkgs efont-unicode). Its
glyphs are up to 12 rows tall, and the game's cell has 11 (text_draw_glyph):
a taller glyph gives up the row whose loss changes it least (`fit`). A glyph
the file already holds stays as it is, so one redrawn by hand is kept.
"""

from __future__ import annotations

import argparse
import gzip
import struct
import sys
from pathlib import Path

from tools import translations as tr

ROWS, COLUMNS = 11, 12
SUBTITLES = tr.ROOT / "src/runtime/crates/xem-core/subtitles"


def pcf_glyphs(data: bytes):
    """A reader of a PCF font's glyphs by character: a glyph's rows of
    COLUMNS bits, the leftmost column the high bit."""
    tables = {}
    for at in range(struct.unpack_from("<I", data, 4)[0]):
        kind, _, _, offset = struct.unpack_from("<4I", data, 8 + 16 * at)
        tables[kind] = offset, ">" if struct.unpack_from("<I", data, offset)[0] & 4 else "<"
    offset, order = tables[1 << 2]  # metrics
    metrics = []
    if struct.unpack_from("<I", data, offset)[0] & 0x100:
        for at in range(struct.unpack_from(order + "H", data, offset + 4)[0]):
            metrics.append([value - 0x80 for value in data[offset + 6 + 5 * at :][:5]])
    else:
        for at in range(struct.unpack_from(order + "I", data, offset + 4)[0]):
            metrics.append(struct.unpack_from(order + "5h", data, offset + 8 + 12 * at))
    offset, order = tables[1 << 3]  # bitmaps
    layout = struct.unpack_from("<I", data, offset)[0]
    count = struct.unpack_from(order + "I", data, offset + 4)[0]
    offsets = struct.unpack_from(f"{order}{count}I", data, offset + 8)
    bitmaps, pad, unit = offset + 8 + 4 * count + 16, 1 << (layout & 3), 1 << (layout >> 4 & 3)
    high_bit_first, high_byte_first = bool(layout & 8), bool(layout & 4)
    offset, order = tables[1 << 5]  # encodings
    first, last, first_high, last_high, _ = struct.unpack_from(order + "5h", data, offset + 4)
    width = last - first + 1
    indices = struct.unpack_from(f"{order}{width * (last_high - first_high + 1)}H", data, offset + 14)

    def glyph(char: str) -> list[int] | None:
        high, low = divmod(ord(char), 0x100)
        if not (first_high <= high <= last_high and first <= low <= last):
            return None
        index = indices[(high - first_high) * width + low - first]
        if index == 0xFFFF:
            return None
        left, right, _, ascent, descent = metrics[index]
        stride = ((right - left + 7) // 8 + pad - 1) // pad * pad
        rows = []
        for y in range(ascent + descent):
            raw = data[bitmaps + offsets[index] + y * stride :][:stride]
            if not high_byte_first and unit > 1:
                raw = b"".join(raw[at : at + unit][::-1] for at in range(0, stride, unit))
            row = 0
            for x in range(right - left):
                bit = raw[x >> 3] >> (7 - (x & 7) if high_bit_first else x & 7) & 1
                if bit and 0 <= left + x < COLUMNS:
                    row |= 1 << (COLUMNS - 1 - left - x)
            rows.append(row)
        return rows

    return glyph


def parts(cells: set[tuple[int, int]], diagonal: bool) -> int:
    """How many connected parts the cells make."""
    steps = [(0, 1), (1, 0), (0, -1), (-1, 0)] + ([(1, 1), (1, -1), (-1, 1), (-1, -1)] if diagonal else [])
    left, count = set(cells), 0
    while left:
        reached, count = [left.pop()], count + 1
        while reached:
            y, x = reached.pop()
            for step in steps:
                cell = y + step[0], x + step[1]
                if cell in left:
                    left.remove(cell)
                    reached.append(cell)
    return count


def shape(rows: list[int]) -> tuple[int, int, int]:
    """What a reader tells a character by: its parts, the spaces its strokes
    enclose and its horizontal strokes."""
    ink = {(y, x) for y, row in enumerate(rows) for x in range(COLUMNS) if row >> (COLUMNS - 1 - x) & 1}
    ground = {(y, x) for y in range(-1, len(rows) + 1) for x in range(-1, COLUMNS + 1)} - ink
    strokes = sum(len(run) >= 3 for row in rows for run in f"{row:012b}".split("0"))
    return parts(ink, True), parts(ground, False), strokes


def shortened(rows: list[int]) -> tuple[float, list[int]]:
    """The rows with one taken out, or two drawn as one, where it changes the
    glyph least, and how much it does."""
    before, best = shape(rows), None
    for at in range(len(rows)):
        choices = [rows[:at] + rows[at + 1 :]]
        near = min((rows[at] & ~(rows[to] if 0 <= to < len(rows) else 0)).bit_count() for to in (at - 1, at + 1))
        losses = [1.5 * near + 0.15 * rows[at].bit_count()]
        if at + 1 < len(rows):
            choices.append(rows[:at] + [rows[at] | rows[at + 1]] + rows[at + 2 :])
            losses.append(1.2 * (rows[at] ^ rows[at + 1]).bit_count())
        for choice, loss in zip(choices, losses, strict=True):
            after = shape(choice)
            loss += 12 * max(0, before[0] - after[0]) + 17 * max(0, after[0] - before[0])
            loss += 14 * max(0, before[1] - after[1]) + 10 * max(0, after[1] - before[1])
            loss += 7 * abs(before[2] - after[2]) + 0.5 * (at in (0, len(rows) - 1))
            if best is None or loss < best[0]:
                best = loss, choice
    return best


def fit(rows: list[int]) -> tuple[int, ...]:
    """A glyph in the game's 11 rows: the whole shortened, or each side of a
    character a blank column parts by itself, whichever changes it less."""
    while len(rows) > ROWS:
        if not rows[0] or not rows[-1]:
            rows = rows[1:] if not rows[0] else rows[:-1]
            continue
        best = shortened(rows)
        ink = 0
        for row in rows:
            ink |= row
        columns = [x for x in range(COLUMNS) if ink >> (COLUMNS - 1 - x) & 1]
        for x in range(columns[0] + 1, columns[-1]):
            if ink >> (COLUMNS - 1 - x) & 1:
                continue
            right = (1 << (COLUMNS - 1 - x)) - 1
            loss, sides = 0.6, []
            for mask in ((1 << COLUMNS) - 1 ^ right, right):
                side = [row & mask for row in rows]
                if side[0] and side[-1]:
                    cost, side = shortened(side)
                else:
                    cost, side = 0.3, side[1:] if not side[0] else side[:-1]
                loss += cost
                sides.append(side)
            if loss < best[0]:
                best = loss, [a | b for a, b in zip(*sides, strict=True)]
        rows = best[1]
    return tuple(rows + [0] * (ROWS - len(rows)))


def gb2312() -> set[str]:
    """The characters of GB2312's levels 1 and 2."""
    return set(bytes([row, cell]).decode("gb2312", "ignore") for row in range(0xB0, 0xF8) for cell in range(0xA1, 0xFF)) - {""}


def used(language: str) -> set[str]:
    """The characters the language's texts and subtitles use that the game's
    font lacks."""
    lines = [match["text"] or "" for lines in tr.shipped_files(language).values() for match in map(tr.LINE_RE.match, lines) if match]
    subtitles = SUBTITLES / f"{language}.txt"
    if subtitles.exists():
        lines += [line.split(" ", 1)[1] for line in subtitles.read_text().splitlines() if line and not line.startswith("#")]
    return {char for line in lines for tag, char in tr.TOKEN_RE.findall(line) if char} - set(tr.CODES)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("language")
    parser.add_argument("font", type=Path)
    parser.add_argument("--all", action="store_true", help="every character of GB2312 besides those used")
    args = parser.parse_args(argv)
    path = tr.SHIPPED / args.language / "font.txt"
    known = tr.read_font(path) if path.exists() else {}
    head = [line for line in path.read_text().splitlines() if line.startswith("#")] if path.exists() else []
    wanted = used(args.language) | (gb2312() | set(known) if args.all else set())
    glyph = pcf_glyphs(gzip.decompress(args.font.read_bytes()))
    lines, missing = [], []
    for char in sorted(wanted):
        rows = known.get(char)
        if rows is None:
            drawn = glyph(char)
            if drawn is None:
                missing.append(char)
                continue
            rows = fit(drawn)
        lines.append(f"{char} " + "".join(f"{row:03x}" for row in rows))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(line + "\n" for line in head + lines))
    print(f"{len(lines)} characters in {path}" + (f"; the font lacks {''.join(missing)}" if missing else ""))
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
