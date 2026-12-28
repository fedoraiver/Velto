"""Host side of the explicitly approved offline mapping protocol."""

from pathlib import Path
import re
import subprocess
import sys
import time

if __package__:
    from . import adapters, packages
else:
    import adapters
    import packages

require = packages.require
WORKER = Path(__file__).resolve().with_name("adapter_worker.py")


def worker(request, check):
    # Only this trusted interpreter receives the registered source. No index,
    # instance data, preset, project path or device handle crosses this pipe.
    with subprocess.Popen([sys.executable, "-I", "-S", "-B", str(WORKER)],
                          cwd=WORKER.parent, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL) as child:
        try:
            data = packages.encode(request)
            while True:
                try:
                    result, _ = child.communicate(data, timeout=min(0.05, check()))
                    break
                except subprocess.TimeoutExpired:
                    data = None
            require(child.returncode == 0 and len(result) <= 128 * 1024,
                    "Offline mapping failed or used unsupported code")
            return packages.decode(result.decode())
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()


def inputs(args, parameters):
    vendors = sorted(p["source"] for p in parameters if p["provider"] == "vendor_api")
    require(sorted(args.vendor) == vendors, "Approve each offline vendor API with --vendor")
    names = {p["source"] for p in parameters if p["provider"] == "preset_file"}
    if not names:
        require(args.preset is None and args.preset_sha256 is None, "Unexpected preset input")
        return None
    require(args.preset is not None and args.preset_sha256, "Approve one preset and its SHA-256")
    packages.directory(args.preset.parent)
    raw = packages.read(args.preset, 16 * 1024)
    require(packages.digest(raw) == args.preset_sha256, "Preset SHA-256 mismatch")
    values = packages.decode(raw.decode())
    require(isinstance(values, dict) and values.keys() == names
            and all(type(v) is int and 0 <= v <= 127 for v in values.values()),
            "Expected only the declared preset fields and 7-bit values")
    return {"sha256": args.preset_sha256, "values": values}


def window_fields(parameters, requests):
    fields = {p["id"]: p for p in parameters if p["provider"] == "window"}
    approved = {}
    for key, mode in requests:
        require(key in fields and key not in approved and mode in ("read", "read-write"),
                "Choose a distinct window field and read or read-write")
        field = fields[key]
        require(field["readable"] and (mode == "read" or field["writable"] and field["undoable"]),
                "Window edits require reversible read and write access")
        approved[key] = mode
    return approved


def validate(parameters, routes, windows):
    fields = {p["id"]: p for p in parameters}
    used = set()
    for row in routes:
        require(row["key"] == row["read"], "Keep the declared read identity")
        read = fields[row["read"]]
        if read["provider"] == "window":
            key = read["id"]
            require(row["write"] in (None, key), "Keep the accessible control identity")
            if windows[key] == "read":
                row["write"] = None
            else:
                require(row["write"] == key, "Window write route unavailable")
        write = fields.get(row["write"])
        require(read["readable"], "Read route requires a readable source")
        if write:
            require(write["readable"] and write["writable"] and write["undoable"],
                    "Write route requires reversible offline access")
            require(all(read.get(k) == write.get(k) for k in ("type", "unit", "min", "max"))
                    and (read == write or {read["provider"], write["provider"]} == {"vst3", "macro"}),
                    "Incompatible read and write sources")
        names = {p["id"] for p in (read, write) if p}
        require(not (names & used), "Duplicate offline route")
        used.update(names)
    require(windows.keys() <= used, "Window read route unavailable")


def prepare(args, *, cancel=None):
    """Run one mapping. An optional threading.Event cancels it without publishing a plan."""
    require(cancel is None or not cancel.is_set(), "Adapter cancelled")
    require(args.root is not None, "Choose a dedicated local directory with --root")
    require(1 <= args.timeout_ms <= 30000, "Expected a timeout of 1 to 30000 ms")
    target = adapters.match(args.root, format=args.format, class_id=args.class_id,
                            version=args.version, instance_id=args.instance_id)
    require(target["interface"] == "adapter", "No unique enabled adapter for this version")
    records, installed, files = adapters.load(args.root)
    pin = target["registry_sha256"]
    require(adapters.INDEX in files and packages.digest(files[adapters.INDEX]) == pin,
            "Adapter registry changed")
    name = target["adapter_id"]
    approval = installed[name]
    windows = window_fields(target["parameters"], getattr(args, "window", []))
    if not windows:
        approval = dict(approval, permissions=[p for p in approval["permissions"]
                                               if p != "windows.control"])
    packages.confirm(args, approval)
    script = records[name]["script"]
    require(script is not None and len(script.encode()) <= 16384,
            "Expected a registered offline handler of at most 16 KiB")
    require(len(target["parameters"]) <= 64, "Expected at most 64 offline control sources")
    parameters = [p for p in target["parameters"] if p["provider"] != "window" or p["id"] in windows]
    for p in parameters:
        provider = p["provider"]
        require(provider in ("vst3", "macro", "midi_cc", "vendor_api", "preset_file", "window"),
                "Unsupported offline source")
        require(provider != "preset_file" or not p["writable"], "Preset input is read-only")
        if isinstance(p["source"], str):
            require(re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]{0,95}", p["source"]),
                    "Expected an offline control name")
        normalized = provider in ("vst3", "macro", "window")
        require(p["type"] == ("scalar" if normalized else "integer") and p.get("min") == 0
                and p.get("max") == (1 if normalized else 127), "Invalid offline control range")
    preset = inputs(args, parameters)
    deadline = time.monotonic() + args.timeout_ms / 1000

    def check():
        require(cancel is None or not cancel.is_set(), "Adapter cancelled")
        remaining = deadline - time.monotonic()
        require(remaining > 0, "Adapter timed out")
        return remaining

    check()
    routes = worker({"script": script, "providers": {p["id"]: p["provider"] for p in parameters}},
                    check)
    check()
    validate(parameters, routes, windows)
    data = packages.encode({"version": 1, "binding": target, "routes": routes,
                            **({"windows": windows} if windows else {}),
                            "handler_sha256": approval["manifest"]["sha256"],
                            "vendors": sorted(args.vendor), "preset": preset})
    packages.directory(args.output.parent)
    require(not args.output.parent.samefile(args.root), "Keep plans outside the registry")
    with packages.locked_store(args.root, create=False):
        _, _, current = adapters.load(args.root, locked=True)
        require(current == files, "Adapter disabled or changed during execution")
        check()
        with args.output.open("xb") as out:
            out.write(data)
    return {"sha256": packages.digest(data), "instance_id": args.instance_id,
            **({"windows": windows} if windows else {}),
            "adapter_id": name, "version": 1, "routes": len(routes)}
