"""Check the Studio One, Pro Tools, Logic Pro, and Bitwig mouse presets."""

import json
from pathlib import Path
import re
import unittest


ASSETS = Path(__file__).resolve().parents[1] / "assets"
KEY = re.compile(r"(?:ctrl\+)?(?:alt\+)?(?:shift\+)?(?:double_)?(?:left|right)")
CONTEXT = re.compile(r"mouseTarget == ([a-z_]+)(?: && tool == (select|draw|erase))?")
TOOLS = ("select", "draw", "erase")
ADAPTATIONS = {
    "studio_one": {
        "delete_note_arrow": ("double_left", "note.delete_at_pointer", "note", "select"),
        "delete_note_paint": ("left", "note.delete_at_pointer", "note", "draw"),
    },
    "pro_tools": {
        "delete_note_pencil": ("alt+left", "note.delete_at_pointer", "note", "draw"),
    },
    "logic_pro": {
        "create_note_pencil": ("ctrl+left", "note.create_at_pointer", "empty_roll", "select"),
        "reset_parameter": ("alt+left", "parameter.reset", "parameter", None),
        "select_pitch": ("left", "piano.select_pitch", "piano_key", None),
    },
    "bitwig": {
        "select_pitch": ("left", "piano.select_pitch", "piano_key", None),
    },
}


def unique_fields(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("Duplicate JSON field")
    return result


def load_json(path):
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)


class MousePresetTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.defaults = {row["id"]: row for row in load_json(ASSETS / "mouse.json")}
        cls.presets = {
            preset_id: load_json(ASSETS / "keymaps" / f"{preset_id}.json")["mouse"]
            for preset_id in ADAPTATIONS
        }

    def test_factory_rows_and_documented_adaptations(self):
        for preset_id, rows in self.presets.items():
            with self.subTest(preset=preset_id):
                self.assertIsInstance(rows, list)
                expected = self.defaults.copy()
                adaptations = ADAPTATIONS[preset_id]
                if "select_pitch" in adaptations:
                    del expected["piano-key"]
                for name, (key, command, target, tool) in adaptations.items():
                    binding_id = f"{preset_id}.mouse.{name}"
                    when = f"mouseTarget == {target}"
                    if tool:
                        when += f" && tool == {tool}"
                    expected[binding_id] = {
                        "id": binding_id, "key": key, "command": command, "when": when,
                    }
                self.assertCountEqual([row["id"] for row in rows], expected.keys())
                self.assertEqual({row["id"]: row for row in rows}, expected)

    def test_local_targets_and_click_count_conflicts(self):
        local_targets = {
            row["command"]: CONTEXT.fullmatch(row["when"])[1]
            for row in self.defaults.values()
        }
        local_targets["note.delete_at_pointer"] = "note"
        for preset_id, rows in self.presets.items():
            occupied = set()
            for row in rows:
                with self.subTest(preset=preset_id, binding=row["id"]):
                    self.assertIsNotNone(KEY.fullmatch(row["key"]))
                    match = CONTEXT.fullmatch(row["when"])
                    self.assertIsNotNone(match)
                    target, tool = match.groups()
                    self.assertEqual(local_targets.get(row["command"]), target)
                    # A single and a double click compete for the same first click.
                    gesture = row["key"].replace("double_", "")
                    for active_tool in (tool,) if tool else TOOLS:
                        slot = (target, active_tool, gesture)
                        self.assertNotIn(slot, occupied)
                        occupied.add(slot)


if __name__ == "__main__":
    unittest.main()
