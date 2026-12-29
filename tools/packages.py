"""Manage a private Velto action manifest without importing or running handlers."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import re
import stat
import sys
import time


MANIFEST_LIMIT = 512 * 1024
SCRIPT_LIMIT = 256 * 1024
INDEX_LIMIT = 4 * 1024 * 1024
TRUSTED = "trusted.json"
PERMISSIONS = {
    "project.read", "selection.read", "project.write", "transport.read", "transport.write",
    "ui.read", "ui.write", "keyboard.write", "midi.write", "graph.read", "plugins.read", "plugins.write", "windows.control", "events.read", "actions.invoke", "exports.write",
    "devices.read", "devices.write", "audio.input", "audio.record",
    "templates.read", "templates.write", "backups.read", "media.read", "files.read", "files.write",
    "resources.purge",
}
FIELDS = {
    "id", "name", "description", "category", "when", "permissions", "expose_to_mcp",
    "inputSchema", "path", "sha256", "edits", "timeout_ms", "shortcut", "panel",
}
EDIT_OPS = {"edit_note", "edit_clip", "edit_track", "set_tempo", "set_track", "set_parameter", "edit_automation",
            "edit_time_map", "edit_curves", "persist_project_id", "edit_plugin_parameter", "set_key_map", "set_instrument_parts"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, allow_nan=False,
                      separators=(",", ":")).encode()


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"Duplicate JSON key {key!r}")
        result[key] = value
    return result


def decode(text):
    value = json.loads(text.removeprefix("\ufeff"), object_pairs_hook=unique_object)
    # Reject non-finite numbers, lone surrogates and excessive serde_json nesting.
    encode(value)

    def check_depth(item, depth):
        if isinstance(item, (list, dict)):
            require(depth < 120, "JSON is nested too deeply")
            for child in item.values() if isinstance(item, dict) else item:
                check_depth(child, depth + 1)

    check_depth(value, 0)
    return value


def checked_stat(path):
    info = path.lstat()
    require(not stat.S_ISLNK(info.st_mode)
            and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            f"Links and reparse points are not allowed: {path}")
    return info


def directory(path):
    for parent in (*reversed(path.parents), path):
        require(stat.S_ISDIR(checked_stat(parent).st_mode), f"Expected a directory: {parent}")


def read(path, limit):
    info = checked_stat(path)
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size <= limit,
            f"Expected a regular, unlinked file of at most {limit} bytes: {path}")
    with path.open("rb") as file:
        require(os.path.samestat(info, os.fstat(file.fileno())), f"File changed: {path}")
        data = file.read(limit + 1)
    require(len(data) == info.st_size, f"File changed: {path}")
    return data


def script_path(name):
    require(isinstance(name, str) and name.endswith(".py"), "Expected a relative .py path")
    parts = name.split("/")
    for part in parts:
        stem = part.partition(".")[0].rstrip().upper()
        require(re.fullmatch(r"[a-zA-Z0-9_. -]+", part) and not part.endswith((".", " "))
                and not re.fullmatch(r"CON|PRN|AUX|NUL|(?:COM|LPT)[0-9]", stem),
                f"Unsafe script path {name!r}")
    return Path(*parts)


def condition(rule):
    """Check the syntax and operand types accepted by protocol/src/conditions.rs."""
    require(len(rule.encode()) <= 4096, "Condition exceeds 4096 bytes")
    if not rule.strip():
        return
    tokens = re.findall(r"""'[^']*'|"[^"]*"|&&|\|\||==|!=|[a-zA-Z0-9_:.-]+|\S""", rule)
    tokens.reverse()
    error = f"Invalid condition {rule!r}"

    def take():
        require(tokens, error)
        return tokens.pop()

    def operand(depth):
        require(depth < 48, error)
        key = take()
        if key == "!":
            operand(depth + 1)
        elif key == "(":
            expression(depth + 1)
            require(take() == ")", error)
        elif key not in ("true", "false"):
            string = key in ("panel", "window", "tool")
            boolean = key in (
                "windowFocus", "textInputFocus", "terminalFocus", "pianoRollFocus",
                "arrangementFocus", "notesSelected", "clipSelected", "trackSelected",
                "playing", "hasProject",
            )
            require(string or boolean or key == "grid", error)
            if tokens and tokens[-1] in ("==", "!="):
                take()
                literal = take()
                if boolean:
                    require(literal in ("true", "false"), error)
                elif string:
                    require(re.fullmatch(r"""'[^']*'|"[^"]*"|[a-zA-Z0-9_:.-]+""", literal), error)
                else:
                    require("_" not in literal and math.isfinite(float(literal)), error)
            else:
                require(boolean, error)

    def expression(depth):
        operand(depth)
        while tokens and tokens[-1] in ("&&", "||"):
            take()
            operand(depth)

    expression(0)
    require(not tokens, error)


def actions(source):
    require(isinstance(source, str) and len(source.encode()) <= MANIFEST_LIMIT,
            "Expected a manifest of at most 512 KiB")
    manifest = decode(source)
    require(isinstance(manifest, dict) and manifest.keys() == {"actions"}
            and isinstance(manifest["actions"], list) and 1 <= len(manifest["actions"]) <= 128,
            "Expected a manifest with 1 to 128 actions")
    seen = set()
    for entry in manifest["actions"]:
        require(isinstance(entry, dict) and entry.keys() <= FIELDS, "Invalid action fields")
        for key in ("id", "name", "description", "category", "when", "shortcut"):
            if key in entry or key in ("id", "name", "description"):
                require(isinstance(entry.get(key), str), f"Expected a string for {key}")
        name = entry["id"]
        require(re.fullmatch(r"user\.[a-zA-Z0-9._-]{1,91}", name) and name not in seen,
                f"Invalid or duplicate action ID {name!r}")
        seen.add(name)
        permissions = entry.get("permissions", [])
        require(isinstance(permissions, list)
                and all(isinstance(p, str) and p in PERMISSIONS for p in permissions)
                and len(permissions) == len(set(permissions)), f"Invalid permissions for {name}")
        require(isinstance(entry.get("expose_to_mcp", False), bool), f"Invalid MCP flag for {name}")
        timeout = entry.get("timeout_ms", 5000)
        require(type(timeout) is int and 0 <= timeout < 2**64, f"Invalid timeout for {name}")
        schema = entry.get("inputSchema", {"type": "object"})
        require(isinstance(schema, dict) and schema.get("type") == "object"
                and isinstance(schema.get("properties", {}), dict), f"Invalid schema for {name}")
        condition(entry.get("when", ""))
        if "path" in entry:
            script_path(entry["path"])
            require("edits" not in entry and isinstance(entry.get("sha256"), str)
                    and re.fullmatch("[0-9a-f]{64}", entry["sha256"]), f"Invalid script for {name}")
        else:
            edits = entry.get("edits")
            require("sha256" not in entry and "project.write" in permissions
                    and isinstance(edits, list) and 1 <= len(edits) <= 8192
                    and all(isinstance(e, dict) and "revision" not in e
                            and isinstance(e.get("op"), str) and e["op"] in EDIT_OPS for e in edits),
                    f"Invalid macro or missing project.write for {name}")
    return manifest["actions"]


def script_name(entry):
    return entry["sha256"] + ".py"


def verify_script(data, entry):
    require(digest(data) == entry["sha256"], f"SHA-256 mismatch for {entry['id']}")
    require("\0" not in data.decode(), f"Invalid script for {entry['id']}")


def read_script(path, entry):
    script = path.parent / script_path(entry["path"])
    directory(script.parent)
    data = read(script, SCRIPT_LIMIT)
    verify_script(data, entry)
    return data


def inspect(path):
    directory(path.parent)
    source = read(path, MANIFEST_LIMIT).decode()
    scripts = {}
    for entry in actions(source):
        if "path" in entry:
            scripts[script_name(entry)] = read_script(path, entry)
    return source, scripts


def review(source):
    entries = actions(source)
    return {
        "sha256": digest(source.encode()),
        "permissions": sorted({p for e in entries for p in e.get("permissions", [])}),
        "expose_to_mcp": any(e.get("expose_to_mcp") for e in entries),
        "actions": entries,
    }


def confirm(args, requested):
    require(args.approve == requested["sha256"], "Confirm the reviewed manifest SHA-256 with --approve")
    require(sorted(args.allow) == requested["permissions"],
            "Use --allow once for each requested permission and no others")


def approve(args, source):
    requested = review(source)
    confirm(args, requested)
    require(args.allow_mcp == requested["expose_to_mcp"],
            "Use --allow-mcp only when the manifest requests MCP exposure")


def version(value):
    part = r"(?:0|[1-9][0-9]{0,8})"
    require(isinstance(value, str) and re.fullmatch(rf"{part}\.{part}\.{part}", value),
            "Expected a numeric major.minor.patch version")
    return tuple(map(int, value.split(".")))


def package_id(name):
    require(re.fullmatch(r"[a-z][a-z0-9_-]*(?:\.[a-z0-9_-]+)*", name) and len(name) <= 64,
            f"Invalid package ID {name!r}")
    return name


def index_name(manifest):
    return f"packages-{digest(manifest)}.json"


def snapshot(packages, scripts):
    """Derive every managed filename and byte from the approved packages."""
    files = {}
    enabled = []
    owners = {}
    for name, package in sorted(packages.items()):
        package_id(name)
        require(isinstance(package, dict) and package.keys() == {"version", "enabled", "manifest"}
                and isinstance(package["enabled"], bool), f"Invalid package record for {name}")
        version(package["version"])
        for entry in actions(package["manifest"]):
            key = entry["id"]
            require(key not in owners, f"Action {key} already belongs to {owners.get(key)}")
            owners[key] = name
            require(len(owners) <= 128, "At most 128 installed actions, including disabled ones")
            if "path" in entry:
                filename = script_name(entry)
                require(filename in scripts, f"Missing installed script for {key}")
                data = scripts[filename]
                verify_script(data, entry)
                files[filename] = data
                entry["path"] = filename
            if package["enabled"]:
                enabled.append(entry)
    manifest = encode({"actions": enabled})
    require(len(manifest) <= MANIFEST_LIMIT, "Combined manifest exceeds 512 KiB")
    index = encode({"packages": packages, "sha256": digest(encode(packages))})
    require(len(index) <= INDEX_LIMIT, "Package records exceed 4 MiB")
    files[index_name(manifest)] = index
    files[TRUSTED] = manifest
    return files


def load(root):
    names = {p.name for p in root.iterdir()} - {".lock"}
    if not names:
        return {}, {}
    require(TRUSTED in names and len(names) <= 130, "Expected a dedicated package store")
    manifest = read(root / TRUSTED, MANIFEST_LIMIT)
    require(index_name(manifest) in names, "Generated manifest changed or its package index is missing")
    index = read(root / index_name(manifest), INDEX_LIMIT)
    record = decode(index.decode())
    require(isinstance(record, dict) and isinstance(record.get("packages"), dict)
            and record.get("sha256") == digest(encode(record["packages"])), "Damaged package index")
    packages = record["packages"]
    scripts = {name: read(root / name, SCRIPT_LIMIT) for name in names
               if re.fullmatch("[0-9a-f]{64}[.]py", name)}
    files = snapshot(packages, scripts)
    require(files.keys() == names and files[TRUSTED] == manifest and files[index_name(manifest)] == index,
            "Store contents differ from the approved packages")
    return packages, files


def cleanup(paths):
    for path in paths:
        try:
            path.unlink()
        except OSError as error:
            print(f"Warning: could not remove {path}: {error}", file=sys.stderr)


def publish(root, old, new):
    # The visible manifest selects its index by hash. A disabled-only change
    # leaves the manifest identical, so only that index needs replacement.
    target = TRUSTED if old.get(TRUSTED) != new[TRUSTED] else index_name(new[TRUSTED])
    publish_store(root, old, new, target)


def publish_store(root, old, new, target):
    """Stage and verify a dedicated store, replacing its visible file last."""
    if old == new:
        return
    pending = root / ".pending"
    created = []
    try:
        for name, data in new.items():
            if name != target and name in old:
                require(old[name] == data, f"Unexpected change to {name}")
                continue
            path = pending if name == target else root / name
            with path.open("xb") as file:
                created.append(path)
                file.write(data)
                file.flush()
                os.fsync(file.fileno())
        for attempt in range(5):
            names = {p.name for p in root.iterdir()} - {".lock"}
            require(names == old.keys() | {p.name for p in created}, "Store changed during update")
            for name, data in old.items():
                require(read(root / name, len(data)) == data, f"Store changed during update: {name}")
            for path in created:
                data = new[target if path == pending else path.name]
                require(read(path, len(data)) == data, f"Staged file changed: {path.name}")
            try:
                os.replace(pending, root / target)
                break
            except PermissionError:
                if attempt == 4:
                    raise
                time.sleep(0.025)
    except BaseException:
        cleanup(created)
        raise
    cleanup(root / name for name in old.keys() - new.keys())


def manage(args, packages, files):
    if args.command == "list":
        return [{"id": name, "version": p["version"], "enabled": p["enabled"],
                 **review(p["manifest"])} for name, p in sorted(packages.items())]
    if args.command == "check":
        return {"verified": len(packages)}
    name = package_id(args.id)
    current = packages.get(name)
    if args.command == "install":
        require(current is None, f"Package {name} is already installed")
    else:
        require(current is not None, f"Package {name} is not installed")
    scripts = files.copy()
    if args.command in ("install", "upgrade"):
        number = version(args.version)
        if current:
            require(number > version(current["version"]), "Upgrade requires a newer version")
        source, incoming = inspect(args.manifest)
        approve(args, source)
        scripts.update(incoming)
        packages[name] = {"version": args.version, "enabled": not current or current["enabled"],
                          "manifest": source}
    elif args.command == "uninstall":
        del packages[name]
    else:
        if args.command == "enable":
            approve(args, current["manifest"])
        current["enabled"] = args.command == "enable"
    publish(args.root, files, snapshot(packages, scripts))
    return {"id": name, "command": args.command, "manifest": str(args.root / TRUSTED)}


@contextmanager
def locked_store(root, *, create=False):
    require(root is not None, "Choose a dedicated local directory with --root before the command")
    if create:
        directory(root.parent)
        root.mkdir(mode=0o700, exist_ok=True)
    directory(root)
    lock = root / ".lock"
    try:
        lock.touch(exist_ok=False)
    except FileExistsError:
        raise ValueError(f"Local store is locked: {root}") from None
    try:
        yield
    finally:
        cleanup([lock])


def run(args):
    if args.command == "inspect":
        source, _ = inspect(args.manifest)
        return review(source)
    with locked_store(args.root, create=args.command == "install"):
        return manage(args, *load(args.root))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--root", type=Path, help="dedicated local package directory")
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("list", "check", "inspect", "install", "upgrade", "disable", "enable", "uninstall"):
        sub = commands.add_parser(command, allow_abbrev=False)
        if command not in ("list", "check", "inspect"):
            sub.add_argument("id", help="local package ID")
        if command in ("install", "upgrade"):
            sub.add_argument("version", help="major.minor.patch")
        if command in ("inspect", "install", "upgrade"):
            sub.add_argument("manifest", type=Path, help="path to a package's trusted.json")
        if command in ("install", "upgrade", "enable"):
            sub.add_argument("--approve", required=True, help="reviewed manifest SHA-256")
            sub.add_argument("--allow", action="append", default=[], help="one requested permission")
            sub.add_argument("--allow-mcp", action="store_true", help="approve requested MCP exposure")
    args = parser.parse_args(argv)
    try:
        print(json.dumps(run(args), indent=2))
    except (OSError, ValueError, RecursionError) as error:
        parser.exit(1, f"Package error: {error}\n")


if __name__ == "__main__":
    main()
