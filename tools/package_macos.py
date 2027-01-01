"""Build and statically check a local Apple Silicon app without launching Velto."""

import argparse
from dataclasses import dataclass
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import stat
import struct
import subprocess
import tempfile
from xml.parsers.expat import ExpatError


ROOT = Path(__file__).resolve().parents[1]
LOCALES = ROOT / "assets/locales/macos"
LANGUAGES = ("en", "zh-Hans")
PROGRAMS = {
    "velto-gui": ("ui", "velto-ui"),
    "velto-engine": ("engine", "velto-engine"),
    "velto-manager": ("manager", "velto-manager"),
    "velto-cli": ("cli", "velto"),
}
MICROPHONE = "NSMicrophoneUsageDescription"
DOCUMENT = "Velto project package"
TYPE = "org.velto.veltopack"


@dataclass(frozen=True)
class Build:
    version: str
    identity: str
    built_at: str

    def validate(self):
        if not re.fullmatch(r"\d+\.\d+\.\d+", self.version):
            raise ValueError("Expected a numeric workspace version")
        if not re.fullmatch(r"[a-f0-9]{7,64}-\d{23}", self.identity):
            raise ValueError("Invalid protocol build ID")
        if (not re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", self.built_at)
                or re.sub(r"\D", "", self.built_at) != self.identity.split("-")[1][:14]):
            raise ValueError("Invalid protocol build timestamp")


def artifacts(messages):
    """Take paths and build identity only from one successful Cargo invocation."""
    versions, programs = set(), {}
    env = icon = None
    finished = False
    for item in messages:
        if finished:
            raise ValueError("Unexpected data after Cargo finished")
        reason = item["reason"]
        if reason == "build-finished":
            finished = item["success"] is True
            continue
        package, _, version = item.get("package_id", "").rpartition("@")
        if reason == "build-script-executed":
            if package.endswith("#velto-protocol"):
                if env is not None:
                    raise ValueError("Ambiguous protocol build")
                env = dict(item["env"])
            elif package.endswith("#velto-ui"):
                if icon is not None:
                    raise ValueError("Ambiguous GUI build")
                icon = Path(item["out_dir"]) / "velto.png"
            else:
                continue
        elif reason == "compiler-artifact" and item.get("executable"):
            name = item["target"]["name"]
            if name not in PROGRAMS:
                raise ValueError(f"Unexpected program {name}")
            folder, crate = PROGRAMS[name]
            path = Path(item["executable"])
            if (item["target"]["kind"] != ["bin"] or name in programs
                    or not package.endswith("#" + crate)
                    or Path(item["manifest_path"]) != ROOT / folder / "Cargo.toml"
                    or path.name != name or not path.is_absolute()):
                raise ValueError(f"Invalid Cargo artifact for {name}")
            programs[name] = path
        else:
            continue
        versions.add(version)
    if (not finished or env is None or icon is None or programs.keys() != PROGRAMS.keys()
            or len(versions) != 1 or len({p.parent for p in programs.values()}) != 1):
        raise ValueError("Expected one complete Cargo build of all four programs")
    build = Build(versions.pop(), env["VELTO_BUILD_ID"], env["VELTO_BUILT_AT"])
    build.validate()
    if build.identity.split("-")[0] != env["VELTO_COMMIT"]:
        raise ValueError("Protocol commit mismatch")
    return build, programs, icon


def compile_programs(release):
    cmd = ["cargo", "build", "--locked", "--offline", "--bins", "--message-format=json-render-diagnostics"]
    for _, crate in PROGRAMS.values():
        cmd.extend(["-p", crate])
    if release:
        cmd.append("--release")
    output = subprocess.run(cmd, cwd=ROOT, check=True, stdout=subprocess.PIPE)
    return artifacts(map(json.loads, output.stdout.splitlines()))


def localized(language):
    path = LOCALES / f"{language}.lproj" / "InfoPlist.strings"
    return plistlib.loads(path.read_bytes())


def inspect_program(name, data, build):
    """Read thin arm64 Mach-O load commands. Never execute a candidate or a helper."""
    if len(data) < 32 or struct.unpack_from("<4I", data) != (0xFEEDFACF, 0x100000C, 0, 2):
        raise ValueError(f"{name} must be a thin arm64 executable")
    count, size = struct.unpack_from("<2I", data, 16)
    offset, end = 32, 32 + size
    minimum = None
    sections = {}
    for _ in range(count):
        if offset + 8 > end or end > len(data):
            raise ValueError(f"Invalid Mach-O commands in {name}")
        cmd, length = struct.unpack_from("<2I", data, offset)
        if length < 8 or offset + length > end:
            raise ValueError(f"Invalid Mach-O command size in {name}")
        if cmd == 0x32:  # LC_BUILD_VERSION
            if length < 24 or minimum is not None:
                raise ValueError(f"Invalid build version in {name}")
            target, minimum = struct.unpack_from("<2I", data, offset + 8)
            if target != 1:
                raise ValueError(f"{name} must target macOS")
        if cmd == 0x19 and data[offset + 8:offset + 24].rstrip(b"\0") == b"__TEXT":  # LC_SEGMENT_64
            if length < 72 or 72 + 80 * struct.unpack_from("<I", data, offset + 64)[0] != length:
                raise ValueError(f"Invalid section count in {name}")
            for pos in range(offset + 72, offset + length, 80):
                key, segment, _, size, start = struct.unpack_from("<16s16sQQI", data, pos)
                key = key.rstrip(b"\0")
                if segment.rstrip(b"\0") != b"__TEXT" or start + size > len(data) or key in sections:
                    raise ValueError(f"Invalid text section in {name}")
                sections[key] = memoryview(data)[start:start + size]
        offset += length
    if offset != end or not minimum or not sections.get(b"__text"):
        raise ValueError(f"Missing macOS executable metadata in {name}")
    constants = bytes(sections.get(b"__const", b""))
    if build.identity.encode() not in constants or build.built_at.encode() not in constants:
        raise ValueError(f"Protocol build mismatch in {name}")
    if name == "velto-gui":
        methods = bytes(sections.get(b"__objc_methname", b"")).split(b"\0")
        if (b"org.velto.desktop" not in bytes(sections.get(b"__cstring", b"")).split(b"\0")
                or b"VeltoFinder" not in bytes(sections.get(b"__objc_classname", b"")).split(b"\0")
                or not {b"open:reply:", b"reopen:reply:", b"willLaunch:"}.issubset(methods)):
            raise ValueError("Missing GUI Finder event handlers")
    if name == "velto-engine":
        raw = bytes(sections.get(b"__info_plist", b"")).rstrip(b"\0")
        if not raw:
            raise ValueError("Missing velto-engine __TEXT,__info_plist")
        embedded = plistlib.loads(raw)
        if (not isinstance(embedded, dict) or embedded.get("CFBundleIdentifier") != "org.velto.engine"
                or embedded.get(MICROPHONE) != localized("en")[MICROPHONE]):
            raise ValueError("Engine identity or microphone purpose mismatch")
    return minimum


def info(build, minimum, hashes):
    return {
        "CFBundleIdentifier": "org.velto.desktop",
        "CFBundleExecutable": "velto-gui",
        "CFBundlePackageType": "APPL",
        "CFBundleName": "Velto",
        "CFBundleDisplayName": "Velto",
        "CFBundleIconFile": "Velto.icns",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleVersion": build.version,
        "CFBundleShortVersionString": build.version,
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": list(LANGUAGES),
        "LSMinimumSystemVersion": f"{minimum >> 16}.{minimum >> 8 & 255}.{minimum & 255}",
        "NSHighResolutionCapable": True,
        MICROPHONE: localized("en")[MICROPHONE],
        "CFBundleDocumentTypes": [{
            "CFBundleTypeName": DOCUMENT,
            "CFBundleTypeRole": "Editor",
            "LSHandlerRank": "Alternate",
            "LSItemContentTypes": [TYPE],
        }],
        "UTExportedTypeDeclarations": [{
            "UTTypeIdentifier": TYPE,
            "UTTypeDescription": DOCUMENT,
            "UTTypeConformsTo": ["public.data"],
            "UTTypeTagSpecification": {"public.filename-extension": ["veltopack"]},
        }],
        "VeltoBuildID": build.identity,
        "VeltoBuiltAt": build.built_at,
        "VeltoSHA256": hashes,
    }


def regular(path, executable=False):
    mode = path.lstat().st_mode
    if not stat.S_ISREG(mode) or (executable and not mode & stat.S_IXUSR):
        raise ValueError(f"Expected a regular {'executable' if executable else 'file'} at {path}")
    return path.read_bytes()


def check_directory(path, expected):
    if not stat.S_ISDIR(path.lstat().st_mode) or {p.name for p in path.iterdir()} != set(expected):
        raise ValueError(f"Unexpected bundle layout at {path}")


def metadata(contents, build):
    minimum, hashes = 0, {}
    for name in PROGRAMS:
        data = regular(contents / "MacOS" / name, executable=True)
        minimum = max(minimum, inspect_program(name, data, build))
        hashes[name] = sha256(data).hexdigest()
    icon = regular(contents / "Resources/Velto.icns")
    if len(icon) < 16 or not icon.startswith(struct.pack(">4sI4sI", b"icns", len(icon), b"ic08", len(icon) - 8)):
        raise ValueError("Invalid app icon")
    hashes["Velto.icns"] = sha256(icon).hexdigest()
    return info(build, minimum, hashes)


def verify(app):
    check_directory(app, ["Contents"])
    contents = app / "Contents"
    check_directory(contents, ["Info.plist", "MacOS", "Resources"])
    check_directory(contents / "MacOS", PROGRAMS)
    resources = contents / "Resources"
    check_directory(resources, ["Velto.icns", *(f"{lang}.lproj" for lang in LANGUAGES)])
    for lang in LANGUAGES:
        directory = resources / f"{lang}.lproj"
        check_directory(directory, ["InfoPlist.strings"])
        strings = plistlib.loads(regular(directory / "InfoPlist.strings"))
        if strings != localized(lang) or not strings[MICROPHONE].strip():
            raise ValueError(f"Invalid {lang} localization")
    actual = plistlib.loads(regular(contents / "Info.plist"))
    build = Build(actual["CFBundleVersion"], actual["VeltoBuildID"], actual["VeltoBuiltAt"])
    build.validate()
    if actual != metadata(contents, build):
        raise ValueError("Bundle metadata or file hash mismatch")
    return build


def package(app, build, programs, icon):
    """Stage and check the complete set before exclusively creating the output."""
    if app.suffix != ".app" or os.path.lexists(app):
        raise ValueError(f"Choose a new .app path: {app}")
    with tempfile.TemporaryDirectory(prefix=".velto-", dir=app.parent) as temp:
        contents = Path(temp) / "Contents"
        binaries = contents / "MacOS"
        binaries.mkdir(parents=True)
        for name in PROGRAMS:
            destination = binaries / name
            destination.write_bytes(regular(programs[name], executable=True))
            destination.chmod(0o755)
        resources = contents / "Resources"
        for lang in LANGUAGES:
            directory = resources / f"{lang}.lproj"
            directory.mkdir(parents=True)
            shutil.copyfile(LOCALES / directory.name / "InfoPlist.strings", directory / "InfoPlist.strings")
        # The GUI build already resizes the factory icon to 256 pixels (ic08).
        png = regular(icon)
        if not png.startswith(b"\x89PNG\r\n\x1a\n") or png[16:24] != struct.pack(">II", 256, 256):
            raise ValueError("Expected the GUI's 256-pixel PNG")
        header = struct.pack(">4sI4sI", b"icns", len(png) + 16, b"ic08", len(png) + 8)
        (resources / "Velto.icns").write_bytes(header + png)
        (contents / "Info.plist").write_bytes(plistlib.dumps(metadata(contents, build)))
        verify(Path(temp))
        app.mkdir()
        try:
            contents.rename(app / "Contents")
        except OSError:
            app.rmdir()
            raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--verify", type=Path, metavar="APP", help="check an existing local bundle only")
    mode.add_argument("--output", type=Path, metavar="APP", help="new .app path (default beside the binaries)")
    parser.add_argument("--release", action="store_true", help="build the Cargo release profile")
    args = parser.parse_args()
    if args.verify and args.release:
        parser.error("--verify does not build")
    try:
        if args.verify:
            app = args.verify.absolute()
            build = verify(app)
        else:
            if (platform.system(), platform.machine()) != ("Darwin", "arm64"):
                parser.error("Build the local app on Apple Silicon")
            build, programs, icon = compile_programs(args.release)
            app = args.output.absolute() if args.output else programs["velto-gui"].with_name("Velto.app")
            package(app, build, programs, icon)
    except (OSError, KeyError, TypeError, ValueError, ExpatError, plistlib.InvalidFileException,
            subprocess.CalledProcessError) as error:
        parser.exit(1, f"Cannot package or verify Velto: {error}\n")
    print(f"{app}  {build.version}  {build.identity}")


if __name__ == "__main__":
    main()
