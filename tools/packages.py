"""Manage a private Velto action manifest without importing or running handlers."""

import argparse
from contextlib import contextmanager
from dataclasses import dataclass, field
import hashlib
import json
import math
import os
from pathlib import Path
import re
import stat
import struct
import sys
import time


MANIFEST_LIMIT = 512 * 1024
SCRIPT_LIMIT = 256 * 1024
BINARY_LIMIT = 64 * 1024 * 1024
INDEX_LIMIT = 4 * 1024 * 1024
TRUSTED = "trusted.json"
RUST_SUFFIX = {
    "wasm": ".wasm",
    "native": ".dylib" if sys.platform == "darwin" else ".dll",
    "process": ".exe",
}
RUST_RISK = {
    "wasm": "Community default: isolated WebAssembly without imports or WASI.",
    "native": f"The {'dylib' if sys.platform == 'darwin' else 'DLL'} runs inside the engine "
              "with unrestricted account access. "
              "It can read or corrupt engine memory and crash the engine. Confirm with --allow-native.",
    "process": "The separate executable runs with unrestricted operating system access "
               "as your account, including files and network. Confirm with --allow-process.",
}
PERMISSIONS = {
    "project.read", "selection.read", "project.write", "transport.read", "transport.write",
    "ui.read", "ui.write", "keyboard.write", "midi.write", "graph.read", "plugins.read", "plugins.write", "windows.control", "events.read", "actions.invoke", "exports.write",
    "devices.read", "devices.write", "audio.input", "audio.record",
    "templates.read", "templates.write", "backups.read", "media.read", "files.read", "files.write",
    "resources.purge",
}
FIELDS = {
    "id", "name", "description", "category", "when", "permissions", "expose_to_mcp",
    "inputSchema", "path", "sha256", "edits", "timeout_ms", "shortcut", "panel", "rust",
}
EDIT_OPS = {"edit_note", "edit_clip", "edit_track", "set_tempo", "set_track", "set_parameter", "edit_automation",
            "edit_mix_snapshot", "edit_track_version", "edit_parameter_macro", "edit_modulation", "edit_vca",
            "edit_time_map", "edit_curves", "persist_project_id", "edit_plugin_parameter", "set_key_map",
            "set_midi_chain", "set_instrument_parts"}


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
        data = file.read(info.st_size + 1)
    require(len(data) == info.st_size, f"File changed: {path}")
    return data


def validate_dylib(data):
    """Mirror the engine's Mach-O preflight without consulting the dynamic loader."""
    invalid = "Expected a thin macOS arm64 Mach-O dynamic library."
    dependency = "Native Rust extensions may only link macOS system libraries."
    require(len(data) >= 32, invalid)
    magic, cpu, subtype, kind, count, size = struct.unpack_from("<6I", data)
    require((magic, cpu, subtype, kind) == (0xFEEDFACF, 0x0100000C, 0, 6)
            and count <= size // 8 and size <= len(data) - 32, invalid)
    pos, end = 32, 32 + size
    macos = False
    for _ in range(count):
        require(pos + 8 <= end, invalid)
        command, length = struct.unpack_from("<II", data, pos)
        require(length >= 8 and length % 8 == 0 and pos + length <= end, invalid)
        if command == 0x32:  # LC_BUILD_VERSION
            require(not macos and length >= 24, invalid)
            platform, tools = struct.unpack_from("<I8xI", data, pos + 8)
            require(platform == 1 and tools == (length - 24) // 8, invalid)
            macos = True
        elif command in (0x0C, 0x80000018, 0x8000001F, 0x20, 0x80000023):
            require(24 <= length <= 1024 + 32, dependency)
            offset, = struct.unpack_from("<I", data, pos + 8)
            require(24 <= offset < length, dependency)
            name, terminated, _ = data[pos + offset:pos + length].partition(b"\0")
            require(terminated and name.startswith((b"/usr/lib/", b"/System/Library/"))
                    and b".." not in name.split(b"/"), dependency)
        else:
            require(command not in (0x24, 0x25, 0x2F, 0x30, 0x06, 0x0E, 0x27), invalid)
        pos += length
    require(macos and pos == end, invalid)


@dataclass(frozen=True)
class Binary:
    # Retain only the verified digest for installed images. A full store can
    # contain 128 images of up to 64 MiB each. Only an incoming copy needs bytes.
    sha256: str
    data: bytes | None = field(compare=False, repr=False)

    @classmethod
    def read(cls, path, *, incoming=False):
        data = read(path, BINARY_LIMIT)
        require(data, f"Empty Rust extension: {path}")
        if path.suffix == ".dylib":
            validate_dylib(data)
        return cls(digest(data), data if incoming else None)


def script_path(name, suffix=".py"):
    require(isinstance(name, str) and name.endswith(suffix), f"Expected a relative {suffix} path")
    parts = name.split("/")
    if suffix != ".py":
        require(len(parts[-1]) > len(suffix), f"Expected a filename before {suffix}")
    for part in parts:
        stem = part.partition(".")[0].rstrip().upper()
        require(re.fullmatch(r"[a-zA-Z0-9_. -]+", part) and not part.endswith((".", " "))
                and not re.fullmatch(r"CON|PRN|AUX|NUL|(?:COM|LPT)[0-9]", stem),
                f"Unsafe {'script' if suffix == '.py' else 'Rust'} path {name!r}")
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
            string = key in ("panel", "window", "tool", "mouseTarget", "snap_mode")
            boolean = key in (
                "windowFocus", "textInputFocus", "terminalFocus", "pianoRollFocus",
                "arrangementFocus", "notesSelected", "clipSelected", "trackSelected",
                "playing", "hasProject", "snap", "snap_bypassed",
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


def rust_suffix(entry):
    rust = entry["rust"]
    require(isinstance(rust, dict) and rust.keys() == {"id", "version", "abi", "runtime"},
            "Expected Rust id, version, abi and runtime only")
    require(isinstance(rust["id"], str)
            and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,95}", rust["id"]),
            "Invalid Rust extension ID")
    version(rust["version"], rust=True)
    require(type(rust["abi"]) is int and rust["abi"] == 1, "Expected Rust ABI 1")
    runtime = rust["runtime"]
    require(isinstance(runtime, str) and runtime in RUST_SUFFIX, "Unknown Rust runtime")
    require(entry.get("permissions"), f"Missing Rust permissions for {entry['id']}")
    require("path" in entry and "edits" not in entry, "Rust actions require a path and forbid edits")
    return RUST_SUFFIX[runtime]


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
        if "path" in entry or "rust" in entry:
            suffix = rust_suffix(entry) if "rust" in entry else ".py"
            script_path(entry["path"], suffix)
            require("edits" not in entry and isinstance(entry.get("sha256"), str)
                    and re.fullmatch("[0-9a-f]{64}", entry["sha256"]), f"Invalid handler for {name}")
        else:
            edits = entry.get("edits")
            require("sha256" not in entry and "project.write" in permissions
                    and isinstance(edits, list) and 1 <= len(edits) <= 8192
                    and all(isinstance(e, dict) and "revision" not in e
                            and isinstance(e.get("op"), str) and e["op"] in EDIT_OPS for e in edits),
                    f"Invalid macro or missing project.write for {name}")
            require(len(edits) == 1 or all(e["op"] != "edit_parameter_macro" for e in edits),
                    f"Submit one parameter macro edit separately for {name}")
    entries = manifest["actions"]
    if any("rust" in e for e in entries):
        first = entries[0]
        require(all("rust" in e and e["rust"] == first.get("rust")
                    and e["path"] == first["path"] and e["sha256"] == first["sha256"]
                    for e in entries), "All Rust package actions must share metadata, path and SHA-256")
    return entries


def handler_name(entry):
    suffix = RUST_SUFFIX[entry["rust"]["runtime"]] if "rust" in entry else ".py"
    return entry["sha256"] + suffix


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
    handlers = {}
    for entry in actions(source):
        if "rust" in entry:
            # The package has a single image, even when it exports many actions.
            image = path.parent / entry["path"]
            directory(image.parent)
            binary = Binary.read(image, incoming=True)
            require(binary.sha256 == entry["sha256"], f"SHA-256 mismatch for {entry['id']}")
            handlers[handler_name(entry)] = binary
            break
        if "path" in entry:
            handlers[handler_name(entry)] = read_script(path, entry)
    return source, handlers


def grants(entries):
    return {
        "permissions": sorted({p for e in entries for p in e.get("permissions", [])}),
        "expose_to_mcp": any(e.get("expose_to_mcp") for e in entries),
    }


def review(source):
    entries = actions(source)
    result = {"sha256": digest(source.encode()), **grants(entries)}
    if "rust" in entries[0]:
        result["risk"] = RUST_RISK[entries[0]["rust"]["runtime"]]
    result["actions"] = entries
    return result


def confirm(args, requested):
    require(args.approve == requested["sha256"], "Confirm the reviewed manifest SHA-256 with --approve")
    require(sorted(args.allow) == requested["permissions"],
            "Use --allow once for each requested permission and no others")


def approve(args, source):
    requested = review(source)
    confirm(args, requested)
    require(args.allow_mcp == requested["expose_to_mcp"],
            "Use --allow-mcp only when the manifest requests MCP exposure")
    runtime = requested["actions"][0].get("rust", {}).get("runtime")
    for mode, allowed in (("native", args.allow_native), ("process", args.allow_process)):
        if mode == runtime:
            require(allowed, RUST_RISK[mode])
        else:
            require(not allowed, f"Use --allow-{mode} only for the {mode} runtime")


def version(value, *, rust=False):
    part = r"(?:0|[1-9][0-9]{0,9})" if rust else r"(?:0|[1-9][0-9]{0,8})"
    require(isinstance(value, str) and re.fullmatch(rf"{part}\.{part}\.{part}", value),
            "Expected a numeric major.minor.patch version")
    numbers = tuple(map(int, value.split(".")))
    require(max(numbers) < 2**32, "Version components must fit in u32")
    return numbers


def package_id(name):
    require(re.fullmatch(r"[a-z][a-z0-9_-]*(?:\.[a-z0-9_-]+)*", name) and len(name) <= 64,
            f"Invalid package ID {name!r}")
    return name


def index_name(manifest):
    return f"packages-{digest(manifest)}.json"


def snapshot(packages, handlers):
    """Derive every managed filename and byte from the approved packages."""
    files = {}
    enabled = []
    owners = {}
    for name, package in sorted(packages.items()):
        require(isinstance(package, dict) and package.keys() == {"version", "enabled", "manifest"}
                and isinstance(package["enabled"], bool), f"Invalid package record for {name}")
        entries = actions(package["manifest"])
        if "rust" in entries[0]:
            rust = entries[0]["rust"]
            require(name == rust["id"] and package["version"] == rust["version"],
                    "Package ID and version must match the Rust extension")
            require(handler_name(entries[0]) not in files,
                    "A Rust binary cannot belong to multiple packages")
        else:
            package_id(name)
            version(package["version"])
        for entry in entries:
            key = entry["id"]
            require(key not in owners, f"Action {key} already belongs to {owners.get(key)}")
            owners[key] = name
            require(len(owners) <= 128, "At most 128 installed actions, including disabled ones")
            if "path" in entry:
                filename = handler_name(entry)
                data = handlers.get(filename)
                if "rust" in entry:
                    require(isinstance(data, Binary), f"Missing installed Rust binary for {key}")
                    require(data.sha256 == entry["sha256"], f"SHA-256 mismatch for {key}")
                else:
                    require(data is not None, f"Missing installed script for {key}")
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
    handlers = {}
    for name in names:
        if re.fullmatch("[0-9a-f]{64}[.]py", name):
            handlers[name] = read(root / name, SCRIPT_LIMIT)
        elif re.fullmatch("[0-9a-f]{64}", name[:64]) and name[64:] in RUST_SUFFIX.values():
            handlers[name] = Binary.read(root / name)
    files = snapshot(packages, handlers)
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


def matches(path, expected):
    if isinstance(expected, Binary):
        return Binary.read(path) == expected
    return read(path, len(expected)) == expected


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
            if isinstance(data, Binary):
                data = data.data
                require(data is not None, f"Missing incoming binary for {name}")
            with path.open("xb") as file:
                created.append(path)
                file.write(data)
                file.flush()
                os.fsync(file.fileno())
        for attempt in range(5):
            names = {p.name for p in root.iterdir()} - {".lock"}
            require(names == old.keys() | {p.name for p in created}, "Store changed during update")
            for name, data in old.items():
                require(matches(root / name, data), f"Store changed during update: {name}")
            for path in created:
                data = new[target if path == pending else path.name]
                require(matches(path, data), f"Staged file changed: {path.name}")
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
        result = {"verified": len(packages)}
        if args.show_manifest:
            require(TRUSTED in files, "No trusted manifest in this store")
            entries = decode(files[TRUSTED].decode())["actions"]
            modes = {e["rust"]["runtime"] for e in entries if "rust" in e}
            result.update(manifest=str(args.root / TRUSTED), trusted_sha256=digest(files[TRUSTED]),
                          **grants(entries), rust_risks={m: RUST_RISK[m] for m in sorted(modes)},
                          actions=entries)
        return result
    name = args.id
    current = packages.get(name)
    if args.command == "install":
        require(current is None, f"Package {name} is already installed")
    else:
        require(current is not None, f"Package {name} is not installed")
    handlers = files.copy()
    if args.command in ("install", "upgrade"):
        if current:
            require(version(args.version, rust=True) > version(current["version"], rust=True),
                    "Upgrade requires a newer version")
        source, incoming = inspect(args.manifest)
        approve(args, source)
        handlers.update(incoming)
        packages[name] = {"version": args.version, "enabled": not current or current["enabled"],
                          "manifest": source}
    elif args.command == "uninstall":
        del packages[name]
    else:
        if args.command == "enable":
            approve(args, current["manifest"])
        current["enabled"] = args.command == "enable"
    new = snapshot(packages, handlers)
    publish(args.root, files, new)
    return {"id": name, "command": args.command, "manifest": str(args.root / TRUSTED),
            "trusted_sha256": digest(new[TRUSTED])}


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
        if command == "check":
            sub.add_argument("--show-manifest", action="store_true",
                             help="show all enabled actions and the raw trusted.json SHA-256 for review")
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
            sub.add_argument("--allow-native", action="store_true", help=RUST_RISK["native"])
            sub.add_argument("--allow-process", action="store_true", help=RUST_RISK["process"])
    args = parser.parse_args(argv)
    try:
        print(json.dumps(run(args), indent=2))
    except (OSError, ValueError, RecursionError) as error:
        parser.exit(1, f"Package error: {error}\n")


if __name__ == "__main__":
    main()
