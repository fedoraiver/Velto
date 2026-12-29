"""Manage local plugin adapters. Only the explicit run command executes mappings."""

import argparse
import json
import math
from pathlib import Path
import re
import sys

if __package__:
    from . import packages
else:
    if __name__ == "__main__":
        # Isolated Python (-I -S) omits the trusted tool directory.
        sys.path.insert(0, str(Path(__file__).resolve().parent))
    import packages


require = packages.require
INDEX = "adapters.json"
PROVIDERS = {
    "vst3": {"plugins.load"},
    "midi_cc": {"plugins.load"},
    "macro": {"plugins.load"},
    "vendor_api": {"plugins.load"},
    "plugin_state": {"plugins.load"},
    "preset_file": {"files.read"},
    "window": {"plugins.load", "windows.control"},
}
CAPABILITIES = {
    "read": "readable", "write": "writable", "automate": "automatable",
    "realtime": "realtime", "undo": "undoable",
}
FLAGS = set(CAPABILITIES.values())
TYPES = {"scalar", "integer", "boolean", "enum", "string", "curve", "array"}
CLASS_ID = re.compile("[a-fA-F0-9]{32}")
ERRORS = (OSError, ValueError, RecursionError)


def valid_class_id(value):
    return isinstance(value, str) and CLASS_ID.fullmatch(value) is not None and int(value, 16) != 0


def validate_key_map(value):
    require(isinstance(value, dict) and value.keys() == {"keys"}
            and isinstance(value["keys"], list) and len(value["keys"]) <= 128,
            "Expected a key map with at most 128 keys")
    used = set()
    for key in value["keys"]:
        require(isinstance(key, dict) and key.keys() <= {"midi", "name", "comment", "color", "keyswitch"},
                "Invalid key map fields")
        midi = key.get("midi")
        require(type(midi) is int and 0 <= midi <= 127 and midi not in used,
                "Expected a unique key map MIDI number from 0 to 127")
        used.add(midi)
        for field, limit in (("name", 64), ("comment", 512)):
            text = key.get(field)
            if text is not None:
                require(isinstance(text, str) and text.strip() and len(text) <= limit
                        and not re.search(r"[\x00-\x1f\x7f-\x9f\ud800-\udfff]", text),
                        f"Invalid key map {field}")
        color = key.get("color")
        if color is not None:
            require(isinstance(color, list) and len(color) == 3
                    and all(type(c) is int and 0 <= c <= 255 for c in color), "Invalid key map color")
        switch = key.get("keyswitch", False)
        require(type(switch) is bool and (switch or color or key.get("name") or key.get("comment")),
                "Invalid or empty key map entry")


def validate_parameter(param):
    fields = {"id", "provider", "source", "type"} | FLAGS
    require(isinstance(param, dict) and fields <= param.keys()
            and param.keys() <= fields | {"unit", "min", "max", "choices", "part"},
            "Invalid parameter fields")
    key = param["id"]
    require(isinstance(key, str) and re.fullmatch(r"[a-zA-Z0-9._-]{1,96}", key),
            "Invalid parameter ID")
    provider, source, kind = param["provider"], param["source"], param["type"]
    require(isinstance(provider, str) and provider in PROVIDERS
            and isinstance(kind, str) and kind in TYPES, f"Invalid provider or type for {key}")
    if "part" in param:
        part = param["part"]
        require(provider == "vst3" and isinstance(part, dict)
                and part.keys() == {"id", "midi_channel", "output"}
                and isinstance(part["id"], str)
                and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_-]{0,122}", part["id"])
                and all(type(part[k]) is int and 1 <= part[k] <= 16
                        for k in ("midi_channel", "output")),
                f"Invalid shared instrument route for {key}")
    if provider in ("vst3", "midi_cc", "macro"):
        require(kind in ("scalar", "integer", "boolean", "enum"),
                f"Expected a scalar control for {key}")
    if provider in ("vst3", "midi_cc"):
        limit = 127 if provider == "midi_cc" else 0xFFFFFFFF
        require(type(source) is int and 0 <= source <= limit, f"Invalid source number for {key}")
    else:
        require(isinstance(source, str) and source.strip() and len(source) <= 256,
                f"Invalid source name for {key}")
    if "unit" in param:
        require(isinstance(param["unit"], str) and param["unit"].strip(), f"Invalid unit for {key}")
    if "min" in param or "max" in param:
        numeric = (int, float) if kind == "scalar" else (int,)
        require(kind in ("scalar", "integer") and type(param.get("min")) in numeric
                and type(param.get("max")) in numeric and param["min"] < param["max"],
                f"Invalid bounds for {key}")
    if kind == "enum" or "choices" in param:
        choices = param.get("choices")
        require(kind == "enum" and isinstance(choices, list) and choices
                and all(isinstance(c, str) and c.strip() for c in choices)
                and len(set(choices)) == len(choices), f"Invalid choices for {key}")

    require(all(type(param[f]) is bool for f in FLAGS) and (param["readable"] or param["writable"]),
            f"Invalid capabilities for {key}")
    if param["undoable"]:
        require(param["readable"] and param["writable"], f"Undo requires read and write for {key}")
    if param["automatable"]:
        require(param["writable"] and provider not in ("plugin_state", "preset_file", "window")
                and kind not in ("string", "curve", "array"), f"Cannot automate {key}")
    if param["realtime"]:
        require(param["automatable"] and provider in ("vst3", "midi_cc", "macro"),
                f"Invalid realtime capability for {key}")
    if provider in ("plugin_state", "preset_file") and param["writable"]:
        require(param["undoable"], f"State writes require undo for {key}")


def validate_host_parts(manifest):
    """A part pins a controller in one complete, declarative host binding."""
    params = manifest["parameters"]
    require("path" not in manifest and "key_map" not in manifest and len(params) <= 64,
            "Shared instrument controls require a declarative host adapter with at most 64 fields")
    sources = set()
    routes = {}
    window = False
    for p in params:
        key = p["id"]
        require(p["type"] == "scalar" and "min" in p and p["readable"]
                and p["writable"] == p["undoable"] and not p["automatable"] and not p["realtime"],
                f"Expected a readable host range with reversible writes for {key}")
        try:
            span = float(p["max"]) - float(p["min"])
        except OverflowError:
            span = math.inf
        require(0 < span < math.inf, f"Invalid host range for {key}")
        source = p["source"]
        if p["provider"] == "window":
            require(not window and not p["writable"] and len(source.encode()) <= 256
                    and not re.search(r"[\x00-\x1f\x7f-\x9f]", source),
                    "Expected at most one valid read-only window field")
            window = True
            continue
        require(p["provider"] == "vst3" and source < 0xFFFFFFFF and source not in sources,
                f"Expected a distinct VST3 ParamID for {key}")
        sources.add(source)
        if "part" in p:
            part = p["part"]
            route = (part["midi_channel"], part["output"])
            require(routes.setdefault(part["id"], route) == route,
                    f"Conflicting shared instrument route for {key}")
    for axis in (0, 1):
        require(len({route[axis] for route in routes.values()}) == len(routes),
                "Use distinct MIDI channels and outputs for different parts")


def review(source):
    require(isinstance(source, str) and len(source.encode()) <= packages.MANIFEST_LIMIT,
            "Expected an adapter manifest of at most 512 KiB")
    manifest = packages.decode(source)
    fields = {"id", "version", "target", "permissions", "parameters"}
    if isinstance(manifest, dict) and "key_map" in manifest:
        validate_key_map(manifest["key_map"])
        fields.add("key_map")
    require(isinstance(manifest, dict) and manifest.keys() in (fields, fields | {"path", "sha256"}),
            "Invalid adapter manifest fields")
    require(isinstance(manifest["id"], str), "Invalid adapter ID")
    packages.package_id(manifest["id"])
    packages.version(manifest["version"])
    target = manifest["target"]
    require(isinstance(target, dict) and target.keys() == {"format", "class_id", "versions"}
            and target["format"] == "vst3" and valid_class_id(target["class_id"]),
            "Expected a vst3 target with a nonzero 32-digit hexadecimal Class ID")
    versions = target["versions"]
    require(isinstance(versions, list) and 1 <= len(versions) <= 128,
            "Expected 1 to 128 exact plugin versions")
    for version in versions:
        packages.version(version)
    require(len(set(versions)) == len(versions), "Duplicate plugin version")
    params = manifest["parameters"]
    if params == [] and "key_map" in manifest:
        require(manifest["key_map"]["keys"] and "path" not in manifest,
                "A key map without parameters must be nonempty and cannot run code")
    else:
        require(isinstance(params, list) and 1 <= len(params) <= 1024, "Expected 1 to 1024 parameters")
    required = set()
    ids = set()
    for param in params:
        validate_parameter(param)
        require(param["id"] not in ids, f"Duplicate parameter ID {param['id']}")
        ids.add(param["id"])
        required.update(PROVIDERS[param["provider"]])
        if param["provider"] == "preset_file" and param["writable"]:
            required.add("files.write")
    if any("part" in param for param in params):
        validate_host_parts(manifest)
    if "path" in manifest:
        packages.script_path(manifest["path"])
        require(isinstance(manifest["sha256"], str) and re.fullmatch("[0-9a-f]{64}", manifest["sha256"]),
                "Expected a lowercase handler SHA-256")
        required.add("code.run")
    permissions = manifest["permissions"]
    require(isinstance(permissions, list) and all(isinstance(p, str) for p in permissions)
            and sorted(permissions) == sorted(required),
            f"Expected exactly these adapter permissions: {sorted(required)}")
    return {"sha256": packages.digest(source.encode()), "permissions": sorted(required),
            "manifest": manifest}


def inspect(path):
    packages.directory(path.parent)
    source = packages.read(path, packages.MANIFEST_LIMIT).decode()
    requested = review(source)
    manifest = requested["manifest"]
    # Keep source bytes inert inside the index, never on the import path.
    script = packages.read_script(path, manifest).decode() if "path" in manifest else None
    return requested, {"manifest": source, "script": script, "enabled": True}


def snapshot(records):
    require(len(records) <= 128, "At most 128 registered adapters")
    data = packages.encode({"adapters": records, "sha256": packages.digest(packages.encode(records))})
    require(len(data) <= packages.INDEX_LIMIT, "Adapter records exceed 4 MiB")
    return {INDEX: data}


def load(root, *, locked=False):
    names = {path.name for path in root.iterdir()}
    if locked:
        names.discard(".lock")
    elif ".lock" in names:
        raise BlockingIOError("Adapter store is locked")
    if not names:
        return {}, {}, {}
    require(names == {INDEX}, "Expected a dedicated adapter store")
    data = packages.read(root / INDEX, packages.INDEX_LIMIT)
    index = packages.decode(data.decode())
    require(isinstance(index, dict) and isinstance(index.get("adapters"), dict)
            and snapshot(index["adapters"])[INDEX] == data, "Damaged adapter index")
    records = index["adapters"]
    installed = {}
    for name, record in records.items():
        require(isinstance(record, dict) and record.keys() == {"manifest", "script", "enabled"}
                and type(record["enabled"]) is bool, "Invalid adapter record")
        requested = review(record["manifest"])
        manifest = requested["manifest"]
        require(name == manifest["id"], "Adapter ID mismatch")
        script = record["script"]
        if "path" in manifest:
            require(isinstance(script, str) and len(script.encode()) <= packages.SCRIPT_LIMIT,
                    "Invalid installed handler")
            packages.verify_script(script.encode(), manifest)
        else:
            require(script is None, "Undeclared handler")
        installed[name] = {"enabled": record["enabled"], **requested}
    return records, installed, {INDEX: data}


def manage(args):
    records, installed, old = load(args.root, locked=True)
    if args.command == "list":
        return list(installed.values())
    if args.command == "check":
        return {"verified": len(installed)}
    if args.command in ("register", "update"):
        requested, record = inspect(args.manifest)
        packages.confirm(args, requested)
        manifest = requested["manifest"]
        name = manifest["id"]
        if args.command == "register":
            require(name not in records, f"Adapter {name} is already registered")
        else:
            require(args.id == name and name in records, "Update requires the registered adapter ID")
            current = installed[name]
            previous = packages.version(current["manifest"]["version"])
            require(packages.version(manifest["version"]) > previous,
                    "Update requires a newer adapter version")
            record["enabled"] = current["enabled"]
        records[name] = record
    else:
        name = args.id
        require(name in records, f"Adapter {name} is not registered")
        if args.command == "revoke":
            del records[name]
        else:
            if args.command == "enable":
                packages.confirm(args, installed[name])
            records[name]["enabled"] = args.command == "enable"
    packages.publish_store(args.root, old, snapshot(records), INDEX)
    return {"id": name, "command": args.command}


def match(root, *, format, class_id, version, instance_id, parameter_id=None,
          operation="discover", failed=False):
    """Resolve metadata only. The caller retains the instance and its opaque state."""
    def standard(reason):
        return {"interface": "standard", "instance_id": instance_id, "reason": reason}

    if failed:
        return standard("adapter_failed")
    if not isinstance(instance_id, str) or not instance_id.strip():
        return standard("invalid_instance")
    if not isinstance(format, str) or format.lower() != "vst3" or not valid_class_id(class_id):
        return standard("unsupported_plugin")
    try:
        packages.version(version)
    except ValueError:
        return standard("unknown_version")
    if root is None:
        return standard("not_registered")
    try:
        root = Path(root)
        packages.directory(root)
        _, installed, files = load(root)
    except BlockingIOError:
        return standard("store_busy")
    except FileNotFoundError:
        return standard("not_registered")
    except ERRORS:
        return standard("store_error")

    candidates = []
    reason = "not_registered"
    for entry in installed.values():
        target = entry["manifest"]["target"]
        if target["class_id"].upper() != class_id.upper():
            continue
        if version not in target["versions"]:
            if reason == "not_registered":
                reason = "unknown_version"
        elif not entry["enabled"]:
            reason = "disabled"
        else:
            candidates.append(entry)
    if not candidates:
        return standard(reason)
    if len(candidates) > 1:
        return standard("conflict")
    entry = candidates[0]
    manifest = entry["manifest"]
    params = manifest["parameters"]
    if parameter_id is not None:
        params = [p for p in params if p["id"] == parameter_id]
        if not params:
            return standard("unknown_parameter")
    if operation != "discover":
        if not isinstance(operation, str) or operation not in CAPABILITIES or parameter_id is None:
            return standard("invalid_operation")
        if not params[0][CAPABILITIES[operation]]:
            return standard("unsupported_operation")
    return {
        "interface": "adapter", "instance_id": instance_id, "adapter_id": manifest["id"],
        "format": "vst3", "class_id": class_id.upper(), "plugin_version": version,
        "registry_sha256": packages.digest(files[INDEX]),
        "adapter_version": manifest["version"], "sha256": entry["sha256"],
        "permissions": entry["permissions"], "parameters": params,
        **({"key_map": manifest["key_map"]} if "key_map" in manifest and operation == "discover" else {}),
    }


def run(args):
    if args.command == "inspect":
        return inspect(args.manifest)[0]
    if args.command == "run":
        if __package__:
            from . import adapter_runtime
        else:
            import adapter_runtime
        return adapter_runtime.prepare(args)
    if args.command == "match":
        require(args.root is not None, "Choose a dedicated local directory with --root before the command")
        result = match(args.root, format=args.format, class_id=args.class_id, version=args.version,
                       instance_id=args.instance_id, parameter_id=args.parameter_id,
                       operation=args.operation, failed=args.failed)
        if args.module_id is None and args.fingerprint is None:
            return result
        require(args.module_id and args.module_id.strip() and args.fingerprint
                and re.fullmatch("[0-9a-f]{64}", args.fingerprint)
                and args.parameter_id is None and result["interface"] == "adapter",
                "Expected one complete adapter match, module ID and lowercase binary SHA-256")
        return {"version": 1, "module_id": args.module_id, "fingerprint": args.fingerprint,
                "binding": result}
    with packages.locked_store(args.root, create=args.command == "register"):
        return manage(args)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--root", type=Path, help="dedicated local adapter directory")
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("inspect", "register", "list", "check", "update", "disable", "enable", "revoke"):
        sub = commands.add_parser(command, allow_abbrev=False)
        if command in ("update", "disable", "enable", "revoke"):
            sub.add_argument("id", help="registered adapter ID")
        if command in ("inspect", "register", "update"):
            sub.add_argument("manifest", type=Path, help="path to the adapter JSON manifest")
        if command in ("register", "update", "enable"):
            sub.add_argument("--approve", required=True, help="reviewed manifest SHA-256")
            sub.add_argument("--allow", action="append", default=[], help="one requested permission")
    sub = commands.add_parser("match", allow_abbrev=False, help="resolve metadata for one instance")
    for key in ("format", "class-id", "version", "instance-id"):
        sub.add_argument("--" + key, required=True)
    sub.add_argument("--parameter-id", help="restrict discovery or check a single parameter")
    sub.add_argument("--module-id", help="pin a discovered VST3 module with --fingerprint")
    sub.add_argument("--fingerprint", help="pin the exact VST3 binary SHA-256 with --module-id")
    sub.add_argument("--operation", default="discover", choices=["discover", *CAPABILITIES])
    sub.add_argument("--failed", action="store_true", help="fall back after an adapter failure")
    sub = commands.add_parser("run", allow_abbrev=False, help="run an approved offline mapping")
    for key in ("format", "class-id", "version", "instance-id", "approve"):
        sub.add_argument("--" + key, required=True)
    sub.add_argument("--allow", action="append", default=[])
    sub.add_argument("--vendor", action="append", default=[], help="one approved offline API name")
    sub.add_argument("--window", nargs=2, action="append", default=[], metavar=("FIELD", "ACCESS"),
                     help="request read or read-write for one simulated editor field")
    sub.add_argument("--preset", type=Path, help="one local read-only JSON input")
    sub.add_argument("--preset-sha256")
    sub.add_argument("--timeout-ms", type=int, default=3000)
    sub.add_argument("--output", required=True, type=Path, help="new private mapping file")
    args = parser.parse_args(argv)
    try:
        print(json.dumps(run(args), indent=2))
    except KeyboardInterrupt:
        parser.exit(1, "Adapter cancelled.\n")
    except ERRORS as error:
        parser.exit(1, f"Adapter error: {error}\n")


if __name__ == "__main__":
    main()
