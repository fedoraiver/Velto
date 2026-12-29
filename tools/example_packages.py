"""Verify the shipped example packages in memory, without launching Velto."""

from hashlib import sha256
import json
from pathlib import Path
import struct
import unittest


ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "examples"
PROJECT = "project.velto"
VOICE = "Media/voice.wav"

# SHA-256 of the original Git source bytes, independent of checkout line endings.
SOURCES = {
    "Sketch": "02d823ac136761e5fd9537b43167458e2330f38f54e2199e94fcb05d1bff936d",
    "Controls": "7bfaeadaf683a8ebd5bba2047359e3dcaa8a3ab8c87fb43279c1cfe037254aa0",
    "Editor": "3be2a70670bcc76e47377563d4b68443fd554e706ad49c7d1169fa033a74b1cd",
    "Offline": "971893ec644b9f60a038f96cfb088c38ed2f023565ecc6dfab24856a2fb98d33",
    "Media": "6e0fbe4ed8b7f1ca1c47d3bc298b6353768f4d85c95ae137b8d62365b44c0104",
    "FL-Studio": "c78dc8286aa5c93cd929df3d365e171c554745c309f5602a1e1f66416efd964f",
}


def package_path(name):
    if name == "Sketch":
        return ROOT / "assets/templates/Sketch.veltopack"
    if name == "FL-Studio":
        return EXAMPLES / "FL-Studio/FL-Studio.veltopack"
    return EXAMPLES / f"{name}.veltopack"


def read_package(data):
    """Read canonical v1 copy fixtures only. Never extract member paths to disk."""
    if data[:8] != b"VELTOPK\0" or len(data) < 44:
        raise ValueError("Invalid package prefix")
    offset = 12 + int.from_bytes(data[8:12], "little")
    raw_header = data[12:offset]
    header = json.loads(raw_header.decode("utf-8"))
    files = {}
    digest = sha256(data[:offset])
    for member in header["files"]:
        size = member["bytes"]
        if type(size) is not int or size < 0 or offset + size > len(data) - 32:
            raise ValueError("Invalid member size")
        body = data[offset:offset + size]
        digest.update(sha256(body).digest())
        files[member["path"]] = body
        offset += size
    if data[offset:] != digest.digest():
        raise ValueError("Invalid package checksum or length")
    # The engine reselects members in sorted order and rejects duplicates.
    entries = [{"path": key, "bytes": len(files[key])} for key in sorted(files)]
    expected = {"version": 1, "media_mode": "copy", "files": entries}
    if raw_header != json.dumps(expected, separators=(",", ":")).encode():
        raise ValueError("Unexpected example package header")
    return files


class ExamplePackages(unittest.TestCase):
    def test_sources_and_inventory(self):
        for name, original in SOURCES.items():
            with self.subTest(example=name):
                files = read_package(package_path(name).read_bytes())
                source = files[PROJECT]
                expected = {PROJECT}
                if name == "Media":
                    # The original mock path cannot be stored in a portable package.
                    self.assertEqual(source.count(b'"Media/voice.wav"'), 1)
                    source = source.replace(b'"Media/voice.wav"', b'"voice.mock"')
                    expected.add(VOICE)
                self.assertEqual(sha256(source).hexdigest(), original)
                for line in source.decode("utf-8").splitlines():
                    if not line.startswith("plugin_state "):
                        continue
                    for key in line.split()[4:]:
                        algorithm, length, digest = key.split(":")
                        self.assertEqual(algorithm, "sha256")
                        member = f".velto-resources/{digest}.blob"
                        expected.add(member)
                        blob = files[member]
                        self.assertEqual(len(blob), int(length))
                        self.assertEqual(sha256(blob).hexdigest(), digest)
                        fixture = EXAMPLES / "adapters" / name.lower() / member
                        self.assertEqual(blob, fixture.read_bytes())
                self.assertEqual(set(files), expected)

    def test_media_placeholder(self):
        data = read_package(package_path("Media").read_bytes())[VOICE]
        size = 12 * 48000 * 2
        self.assertEqual(struct.unpack("<4sI8sIHHIIHH4sI", data[:44]), (
            b"RIFF", size + 36, b"WAVEfmt ", 16, 1, 1, 48000, 96000, 2, 16, b"data", size,
        ))
        self.assertEqual(len(data), 44 + size)
        self.assertFalse(any(data[44:]))

    def test_fl_studio_parts(self):
        path = package_path("FL-Studio")
        self.assertIn("FL-Studio", [entry.name for entry in EXAMPLES.iterdir()])
        parts = json.loads(path.with_name("parts.json").read_text(encoding="utf-8"))
        source = read_package(path.read_bytes())[PROJECT].decode("utf-8")
        lines = [line for line in source.splitlines() if line.startswith("instrument_part ")]
        self.assertEqual(lines, [
            'instrument_part {id} {instance} {track} {midi_channel} {output} "{name}" {mixer_insert}'
            .format(**part) for part in parts["parts"]
        ])

    def test_reject_corruption(self):
        data = package_path("Offline").read_bytes()
        damaged = bytearray(data)
        damaged[-33] ^= 1
        with self.assertRaisesRegex(ValueError, "member size"):
            read_package(data[:-1])
        for invalid in (damaged, data + b"\0"):
            with self.assertRaisesRegex(ValueError, "checksum or length"):
                read_package(invalid)


if __name__ == "__main__":
    unittest.main()
