"""Validate the four mouse presets without starting Velto."""

import json
import re
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "assets"
DOCUMENTS = ROOT / "docs" / "keymaps"
EXPECTED = {
    "fl_studio": (
        "FL Studio",
        [
            ("create_note", "left", "note.create_at_pointer", "empty_roll", "tool == select"),
            ("delete_note", "right", "note.delete_at_pointer", "note", "(tool == select || tool == draw)"),
        ],
    ),
    "cubase": (
        "Cubase",
        [
            ("draw_note_with_alt", "alt+left", "note.create_at_pointer", "empty_roll", "tool == select"),
            ("delete_note", "double_left", "note.delete_at_pointer", "note", "tool == select"),
        ],
    ),
    "live": (
        "Ableton Live",
        [
            ("delete_note", "double_left", "note.delete_at_pointer", "note", "tool == select"),
            ("erase_note_in_draw", "left", "note.delete_at_pointer", "note", "tool == draw"),
        ],
    ),
    "reaper": (
        "REAPER",
        [
            ("delete_note", "double_left", "note.delete_at_pointer", "note", "tool == select"),
            ("add_envelope_point", "shift+left", "automation.add_point", "automation", ""),
        ],
    ),
}


def unique_fields(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("Duplicate JSON field")
    return fields


def load_json(path):
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)


def load_mouse(preset):
    return load_json(ASSETS / "keymaps" / f"{preset}.json")["mouse"]


class MousePresetTests(unittest.TestCase):
    def test_complete_mouse_arrays(self):
        factory = load_json(ASSETS / "mouse.json")
        self.assertEqual([row for row in factory if row["id"] == "arrangement-ruler"], [{
            "id": "arrangement-ruler",
            "key": "double_left",
            "command": "velto.reset_loop_range",
            "when": "mouseTarget == arrangement_loop_band",
        }])
        for preset, (_, added) in EXPECTED.items():
            with self.subTest(preset=preset):
                expected = [
                    row for row in factory
                    if preset != "fl_studio" or row["id"] != "empty-roll"
                ]
                for name, key, command, target, tool_condition in added:
                    condition = f"mouseTarget == {target}"
                    if tool_condition:
                        condition += f" && {tool_condition}"
                    expected.append({
                        "id": f"{preset}.mouse.{name}",
                        "key": key,
                        "command": command,
                        "when": condition,
                    })
                self.assertEqual(load_mouse(preset), expected)

    def test_click_counts_cannot_compete(self):
        for preset in EXPECTED:
            with self.subTest(preset=preset):
                owners = {}
                for row in load_mouse(preset):
                    *modifiers, gesture = row["key"].split("+")
                    self.assertRegex(gesture, r"^(?:double_)?(?:left|right)$")
                    button = gesture.removeprefix("double_")
                    target = re.match(r"^mouseTarget == (\w+)", row["when"])
                    self.assertIsNotNone(target, row)
                    tools = re.findall(r"\btool == (\w+)", row["when"])
                    slot = (button, frozenset(modifiers), target[1])
                    for previous_tools, previous_id in owners.get(slot, []):
                        self.assertTrue(
                            tools and previous_tools and set(tools).isdisjoint(previous_tools),
                            f"{previous_id} competes with {row['id']} for {slot}",
                        )
                    owners.setdefault(slot, []).append((tools, row["id"]))

    def test_both_guides_list_each_added_gesture(self):
        for filename in ("k13.md", "k13.zh.md"):
            guide = (DOCUMENTS / filename).read_text(encoding="utf-8")
            for preset, (heading, _) in EXPECTED.items():
                with self.subTest(document=filename, preset=preset):
                    section = guide.split(f"\n## {heading}\n", 1)[1].split("\n## ", 1)[0]
                    documented = re.findall(r"^\| `([^`]+)` \| [^|]+ \| [^`]*`([^`]+)`", section, re.M)
                    configured = [
                        (row["key"], row["command"]) for row in load_mouse(preset)
                        if row["id"].startswith(f"{preset}.mouse.")
                    ]
                    self.assertEqual(documented, configured)


if __name__ == "__main__":
    unittest.main()
