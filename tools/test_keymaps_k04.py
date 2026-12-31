"""Static checks for the two K04 base presets and their shortcut tables."""

import json
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[1]
PRESETS = {"logic_pro": ("Logic Pro", "12.3"), "bitwig": ("Bitwig Studio", "6.0")}
FOCUS = "windowFocus && !textInputFocus && !terminalFocus"
PROJECT = FOCUS + " && hasProject"
EDITOR = "(arrangementFocus || pianoRollFocus)"
STROKE = re.compile(r"(?:ctrl\+)?(?:alt\+)?(?:shift\+)?(?:[a-z0-9]|up|down|left|right|"
                    r"backspace|delete|space|enter|comma|plus|minus|escape)")

# These are the only conditions in the tables. Compare them as data, without
# executing expressions or implementing a second general-purpose when parser.
EDITORS = {"clip", "no clip", "notes", "no notes"}
ALL = EDITORS | {"curves", "other"}
CONTEXTS = {
    "Any panel": (FOCUS, ALL),
    "Project open": (PROJECT, ALL),
    "Selected track": (PROJECT + " && trackSelected", ALL),
    "Arrangement or Piano roll": (PROJECT + " && " + EDITOR, EDITORS),
    "Either editor, stopped or paused": (PROJECT + " && !playing && " + EDITOR, EDITORS),
    "Selected clip or notes": (
        PROJECT + " && ((arrangementFocus && clipSelected) || (pianoRollFocus && notesSelected))",
        {"clip", "notes"},
    ),
    "Either editor, no selection": (
        PROJECT + " && ((arrangementFocus && !clipSelected) || (pianoRollFocus && !notesSelected))",
        {"no clip", "no notes"},
    ),
    "Arrangement, selected clip": (PROJECT + " && arrangementFocus && clipSelected", {"clip"}),
    "Piano roll, active clip": (PROJECT + " && pianoRollFocus && clipSelected", {"notes", "no notes"}),
    "Piano roll, selected notes": (PROJECT + " && pianoRollFocus && notesSelected", {"notes"}),
    "Selected notes, grid on": (PROJECT + " && pianoRollFocus && notesSelected && grid != 0", {"notes"}),
    "Curves": (PROJECT + " && panel == curves", {"curves"}),
}


def unique_fields(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("Duplicate JSON field")
    return obj


def rows(filename):
    path = ROOT / "docs" / "keymaps" / filename
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("| ") and "`" in line:
            logic, bitwig, context, action, command = line.strip("|").strip().split(" | ")
            yield logic, bitwig, context, action, command


class PresetTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.presets = {}
        for name in PRESETS:
            path = ROOT / "assets" / "keymaps" / f"{name}.json"
            cls.presets[name] = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)

    def test_versioned_base_bindings(self):
        for name, data in self.presets.items():
            title, version = PRESETS[name]
            self.assertEqual(set(data), {"schema", "id", "name", "version", "platform", "reference", "keys", "mouse"})
            self.assertEqual((data["id"], data["name"], data["platform"]), (name, title, "Windows"))
            self.assertIn(version, data["reference"])
            self.assertEqual((data["schema"], data["version"]), (1, 1))
            self.assertTrue(data["keys"])
            seen = set()
            for binding in data["keys"]:
                with self.subTest(preset=name, binding=binding["id"]):
                    self.assertEqual(set(binding), {"id", "key", "command", "when"})
                    self.assertRegex(binding["id"], rf"^{name}\.[a-z][a-z0-9_]*$")
                    self.assertNotIn(binding["id"], seen)
                    seen.add(binding["id"])
                    self.assertRegex(binding["command"], r"^(velto|note|clip|curve)\.[a-z_]+$")
                    self.assertNotIn(binding["command"], {"velto.copy", "velto.delete"})
                    for stroke in binding["key"].split(" "):
                        self.assertIsNotNone(STROKE.fullmatch(stroke), stroke)

    def test_tables_cover_keys_commands_and_conditions(self):
        expected = {name: [] for name in PRESETS}
        for en, zh in zip(rows("k04.md"), rows("k04.zh.md"), strict=True):
            self.assertEqual((en[:2], en[4]), (zh[:2], zh[4]))
            when, _ = CONTEXTS[en[2]]
            for name, cell in zip(PRESETS, en[:2], strict=True):
                for key in re.findall(r"`([^`]+)`", cell):
                    expected[name].append((key.lower(), en[4].strip("`"), when))
        for name, data in self.presets.items():
            actual = [(b["key"], b["command"], b["when"]) for b in data["keys"]]
            self.assertCountEqual(actual, expected[name], name)

    def test_zoom_alternatives_are_editor_shortcuts(self):
        for name, zoom_in, zoom_out in [
            ("logic_pro", ["ctrl+right"], ["ctrl+left"]),
            ("bitwig", ["plus", "shift+plus", "ctrl+plus", "ctrl+shift+plus"], ["minus", "ctrl+minus"]),
        ]:
            for action, keys in [("velto.zoom_in", zoom_in), ("velto.zoom_out", zoom_out)]:
                with self.subTest(preset=name, action=action):
                    rows = [row for row in self.presets[name]["keys"] if row["command"] == action]
                    self.assertCountEqual([(row["key"], row["when"]) for row in rows],
                                          [(key, PROJECT + " && " + EDITOR) for key in keys])

    def test_no_overlapping_keys_or_shadowed_shortcuts(self):
        states = dict(CONTEXTS.values())
        for name, data in self.presets.items():
            for state in ALL:
                with self.subTest(preset=name, state=state):
                    keys = [b["key"] for b in data["keys"] if state in states[b["when"]]]
                    self.assertCountEqual(keys, set(keys))
                    for key in keys:
                        self.assertFalse(any(other.startswith(key + " ") for other in keys), key)


if __name__ == "__main__":
    unittest.main()
