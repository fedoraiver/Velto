"""Verify bilingual Markdown pairs or record explicitly reviewed translations."""

import argparse
import hashlib
import json
from itertools import zip_longest
import os
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit

try:
    from markdown_it import MarkdownIt
except ModuleNotFoundError as error:
    raise SystemExit("Activate the documentation environment or install tools/requirements-docs.txt.") from error

ROOT = Path(__file__).resolve().parents[1]
LANGUAGE_LABEL = json.loads((ROOT / "assets/locales/zh-CN.json").read_text("utf-8"))["Chinese"]
MARKDOWN = MarkdownIt().enable("table")
SUFFIXES = (".zh.md", ".md", ".i18n.yaml")


def stem(path):
    for suffix in SUFFIXES:
        if path.name.endswith(suffix):
            return path.with_name(path.name.removesuffix(suffix))
    return path


def discover(root):
    # Include new, untracked translations and orphaned records.
    for directory, folders, files in os.walk(root):
        folders[:] = [d for d in folders if d not in {".git", "target", "node_modules", ".venv"}]
        if Path(directory) == root / "tmp" and "review-docs" in folders:
            folders.remove("review-docs")
        for name in files:
            if name.endswith(SUFFIXES):
                yield stem(Path(directory) / name)


def link_target(href, path, root, zh):
    url = urlsplit(href)
    if url.scheme or url.netloc or not url.path:
        return href
    target = (path.parent / unquote(url.path)).resolve()
    if not target.is_relative_to(root) or not target.exists():
        raise ValueError(f"{path.name}: broken local link {href}")
    if target.suffix == ".md":
        if target.name.endswith(".zh.md") != zh:
            raise ValueError(f"{path.name}: wrong language for {href}")
        target = target.with_name(stem(target).name + ".md")
    return target.relative_to(root).as_posix(), url.query, url.fragment


def parse(path, root, zh):
    source = path.read_text(encoding="utf-8-sig")
    # Skill metadata precedes the title. Keep it in the first section's hash
    # and preserve line numbers for code fences in the Markdown body.
    body = source
    if stem(path).name == "SKILL" and source.startswith("---\n"):
        header = re.match(r"---\n.*?\n---(?:\n|$)", source, re.S)
        if not header:
            raise ValueError(f"{path.name}: unterminated skill frontmatter")
        body = "\n" * header.group().count("\n") + source[header.end():]
    tokens = MARKDOWN.parse(body)
    name = stem(path).name
    switcher = f"[English]({name}.md) | {LANGUAGE_LABEL}" if zh else f"English | [{LANGUAGE_LABEL}]({name}.zh.md)"
    # The first two blocks each consist of an opening, inline and closing token.
    if (len(tokens) < 6 or tokens[0].tag != "h1" or tokens[3].type != "paragraph_open"
            or tokens[4].content != switcher):
        raise ValueError(f"{path.name}: expected an H1 followed by {switcher}")
    switcher_token = tokens[4]

    lines = source.splitlines(keepends=True)
    headings = []
    structure = []
    for index, token in enumerate(tokens):
        # Cells without a source range inherit the location of their table row.
        if token.map:
            line = token.map[0] + 1
        if token.type == "heading_open":
            structure.append((line, token.tag, token.level))
            if token.level == 0:
                headings.append((token.map[0], int(token.tag[1]), tokens[index + 1].content))
        elif token.type in ("fence", "code_block"):
            structure.append((line, token.type, token.markup, token.info, token.content))
            # Code is shared verbatim. Editing it in both editions needs no new hashes.
            start, end = token.map
            for offset in range(start, end):
                lines[offset] = ""
        elif token.type in ("bullet_list_open", "ordered_list_open", "list_item_open",
                            "table_open", "tr_open", "th_open", "td_open"):
            structure.append((line, token.tag, token.level, token.attrs.get("start", 1)))
        elif token.type == "inline" and token is not switcher_token:
            for child in token.children:
                if child.type in ("link_open", "image"):
                    href = child.attrs["href" if child.type == "link_open" else "src"]
                    structure.append((line, child.type, link_target(href, path, root, zh)))

    sections = []
    for i, (start, depth, title) in enumerate(headings):
        end = headings[i + 1][0] if i + 1 < len(headings) else len(lines)
        text = "".join(lines[start if i else 0:end]).strip()
        sections.append((depth, title, hashlib.sha256(text.encode()).hexdigest()[:16]))
    return structure, sections


def record(en, zh, root):
    en_structure, english = parse(en, root, False)
    zh_structure, chinese = parse(zh, root, True)
    for left, right in zip_longest(en_structure, zh_structure, fillvalue=("EOF", "end")):
        if left[1:] != right[1:]:
            raise ValueError(f"structure mismatch: {en.name}:{left[0]} ({left[1]}) "
                             f"vs {zh.name}:{right[0]} ({right[1]})")

    ancestors = []
    entries = {}
    for (depth, title, en_hash), (_, _, zh_hash) in zip(english, chinese, strict=True):
        while ancestors and ancestors[-1][0] >= depth:
            ancestors.pop()
        slug = re.sub("[^a-z0-9]+", "-", title.lower()).strip("-") or "section"
        ancestors.append((depth, slug))
        key = "/" + "/".join(part for _, part in ancestors)
        unique = key
        repeat = 1
        while unique in entries:
            repeat += 1
            unique = f"{key}~{repeat}"
        entries[unique] = (en_hash, zh_hash)
    return entries


def render(entries):
    return "".join(f"{key}:\n  en: {en}\n  zh: {zh}\n" for key, (en, zh) in entries.items())


def changes(previous, entries):
    saved = {key: (en, zh) for key, en, zh in re.findall(
        r"^(/[\w/~-]+):\n  en: ([0-9a-f]{16})\n  zh: ([0-9a-f]{16})$", previous, re.M
    )}
    if render(saved) != previous:
        return "invalid record"
    diff = []
    for key, hashes in entries.items():
        if key not in saved:
            diff.append(f"{key} (new)")
            continue
        sides = [lang for lang, old, new in zip(("en", "zh"), saved[key], hashes) if old != new]
        if sides:
            diff.append(f"{key} ({', '.join(sides)})")
    diff.extend(f"{key} (removed)" for key in saved.keys() - entries.keys())
    return ", ".join(diff) or "section order changed"


def main(argv=None, root=ROOT):
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--list", action="store_true", help="report status without failing on drift")
    mode.add_argument("--write", action="store_true", help="record reviewed pairs")
    parser.add_argument("--all", action="store_true", help="explicitly confirm all pairs with --write")
    parser.add_argument("paths", nargs="*", type=Path, help="pair stems or files, relative to the caller")
    args = parser.parse_args(argv)
    if args.all and (args.paths or not args.write):
        parser.error("use --all only with --write and without paths")
    if args.write and not (args.paths or args.all):
        parser.error("--write requires reviewed pair paths or --all")

    pairs = {stem(p.resolve()) for p in args.paths} if args.paths else set(discover(root))
    if not pairs or any(not p.is_relative_to(root) or p == root for p in pairs):
        parser.error("expected document pairs inside the repository")
    failed = False
    pending = {}
    for base in sorted(pairs):
        label = base.relative_to(root).as_posix()
        en, zh, meta = (base.with_name(base.name + ext) for ext in (".md", ".zh.md", ".i18n.yaml"))
        missing = [p.name for p in (en, zh) if not p.is_file()]
        if missing:
            print(f"missing      {label}: {', '.join(missing)}")
            failed = True
            continue
        try:
            if meta.is_symlink():
                raise ValueError("expected a regular record file")
            entries = record(en, zh, root)
            expected = render(entries)
            previous = meta.read_text(encoding="utf-8") if meta.exists() else None
            if previous == expected:
                print(f"ok           {label}")
            elif args.write:
                pending[meta] = expected
            elif previous is None:
                print(f"missing      {label}: {meta.name}")
                failed = True
            else:
                raise ValueError(changes(previous, entries))
        except (ValueError, OSError) as error:
            print(f"out-of-sync  {label}: {error}")
            failed = True
    if failed:
        return 0 if args.list else 1
    for path, contents in pending.items():
        path.write_text(contents, encoding="utf-8", newline="\n")
        print(f"recorded     {path.relative_to(root).as_posix()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
