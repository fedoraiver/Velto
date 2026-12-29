"""Check the three Windows presets and their shortcut tables without starting Velto."""

from collections import defaultdict
import json
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[1]
PRESETS = {
    "fl_studio": ("FL Studio", "FL Studio 26.2.3"),
    "cubase": ("Cubase", "Cubase Pro 15.0"),
    "live": ("Ableton Live", "Ableton Live 12"),
}
GUARD = "windowFocus && !textInputFocus && !terminalFocus"
# Each label in the English table denotes one condition in these files.
SCOPES = {
    "Window": "",
    "Outside Mixer": "panel != mixer",
    "Outside Piano roll": "!pianoRollFocus",
    "Project": "hasProject",
    "Arrangement": "arrangementFocus",
    "Idle arrangement": "arrangementFocus && !playing",
    "Arrangement track": "arrangementFocus && trackSelected",
    "Mixer track": "panel == mixer && trackSelected",
    "Track": "(arrangementFocus || panel == mixer) && trackSelected",
    "Clip": "arrangementFocus && clipSelected",
    "Piano roll": "pianoRollFocus",
    "Piano clip": "pianoRollFocus && clipSelected",
    "Notes": "pianoRollFocus && notesSelected",
    "Editors": "(arrangementFocus || pianoRollFocus)",
    "Selection": "((arrangementFocus && clipSelected) || (pianoRollFocus && notesSelected))",
    "Curves": "panel == curves && hasProject",
}
CONDITIONS = {label: f"{GUARD} && {suffix}" if suffix else GUARD
              for label, suffix in SCOPES.items()}
COMMANDS = {
    "note.copy", "note.cut", "note.paste", "note.delete", "clip.delete", "curve.select_all", "curve.delete",
    "curve.select", "curve.pencil", "curve.erase",
} | {f"velto.{action}" for action in (
    "new open copy export export_midi import_midi play stop loop click undo redo settings "
    "toggle_arrangement toggle_piano toggle_steps toggle_mixer toggle_browser toggle_inspector "
    "piano mixer browser tool_select draw erase toggle_draw toggle_snap toggle_solo toggle_mute "
    "add_clip add_track split_clip split_notes select_all deselect duplicate quantize up down "
    "octave_up octave_down fit zoom_in zoom_out zoom_selection"
).split()}
KEY = re.compile(
    r"^(?:ctrl\+)?(?:alt\+)?(?:shift\+)?(?:[a-z0-9]|f[1-9]|f10|space|up|down|delete|"
    r"backspace|insert|pageup|pagedown|home|comma|minus|plus|equals)$"
)


def read_json(path):
    def unique_fields(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError(f"Duplicate field in {path}")
        return obj

    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)


def tables(filename):
    text = (ROOT / "docs/keymaps" / filename).read_text(encoding="utf-8")
    sections = text.split("\n## ")[1:]
    row = re.compile(r"^\| ([^|\n]+) \| ([^|\n]+) \| [^|\n]+ \| `([^`\n]+)` \|$", re.M)
    return [row.findall(section) for section in sections]


class WindowsKeymaps(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.presets = {
            name: read_json(ROOT / "assets/keymaps" / f"{name}.json") for name in PRESETS
        }

    def test_base_bindings(self):
        for name, preset in self.presets.items():
            with self.subTest(preset=name):
                title, reference = PRESETS[name]
                self.assertEqual({k: v for k, v in preset.items() if k not in ("keys", "mouse")}, {
                    "schema": 1, "id": name, "name": title, "version": 1,
                    "platform": "Windows", "reference": reference,
                })
                self.assertTrue(preset["mouse"])
                rows = preset["keys"]
                self.assertEqual(len(rows), len({row["id"] for row in rows}))
                for row in rows:
                    self.assertIn(row["command"], COMMANDS)
                    self.assertRegex(row["id"], rf"^{name}\.[a-z][a-z0-9_]*$")
                    self.assertRegex(row["key"], KEY)
                    self.assertNotEqual(row["key"], "ctrl+s")
                    self.assertEqual(set(row) - {"physical"}, {"id", "command", "key", "when"})
                    self.assertIs(row.get("physical", False), row["key"] in {
                        "shift+4", "shift+5", "shift+equals",
                    })
                    if row["command"] == "velto.copy":
                        self.assertEqual(row["key"], "ctrl+shift+s")
                for key, action, scope in [("c", "copy", "Notes"), ("x", "cut", "Notes"),
                                           ("v", "paste", "Piano clip")]:
                    self.assertEqual([(r["command"], r["when"]) for r in rows
                                      if r["key"] == f"ctrl+{key}"],
                                     [(f"note.{action}", CONDITIONS[scope])])

    def test_key_reuse_is_limited_to_disjoint_contexts(self):
        allowed = [
            {"Clip", "Notes", "Curves"}, {"Piano clip", "Curves"},
            {"Editors", "Curves"}, {"Piano roll", "Outside Piano roll"},
        ]
        scopes_by_condition = {condition: label for label, condition in CONDITIONS.items()}
        for name, preset in self.presets.items():
            seen = defaultdict(set)
            for row in preset["keys"]:
                with self.subTest(preset=name, binding=row["id"]):
                    scope = scopes_by_condition[row["when"]]
                    scopes = seen[row["key"]]
                    self.assertNotIn(scope, scopes)
                    scopes.add(scope)
                    if len(scopes) > 1:
                        self.assertTrue(any(scopes <= group for group in allowed))

    def test_editor_routing_and_history(self):
        for name, preset in self.presets.items():
            by_id = {row["id"]: row for row in preset["keys"]}
            routes = {
                "fl_studio": {"toggle_arrangement": "f5", "toggle_piano": "f7",
                              "toggle_mixer": "f9", "split_clip": "insert", "split_notes": "ctrl+u"},
                "cubase": {"toggle_snap": "j", "split_clip": "alt+x"},
                "live": {"toggle_draw": "b", "split_clip": "ctrl+e", "split_notes": "ctrl+e"},
            }[name]
            routes.update(undo="ctrl+z", redo="ctrl+y" if name == "live" else "ctrl+shift+z")
            for action, key in routes.items():
                with self.subTest(preset=name, action=action):
                    row = by_id[f"{name}.{action}"]
                    scope = {"split_clip": "Clip", "split_notes": "Notes",
                             "toggle_snap": "Editors", "toggle_draw": "Editors"}.get(action, "Window")
                    self.assertEqual(row["when"], CONDITIONS[scope])
                    self.assertEqual((row["key"], row["command"]), (key, f"velto.{action}"))

    def test_both_tables_cover_the_bindings(self):
        english = tables("k02.md")
        chinese = tables("k02.zh.md")
        self.assertEqual(len(english), 1 + len(PRESETS))
        self.assertEqual(len(chinese), len(english))
        for en, zh in zip(english, chinese):
            self.assertEqual([row[1:] for row in en], [row[1:] for row in zh])
        for index, (name, preset) in enumerate(self.presets.items(), start=1):
            with self.subTest(preset=name):
                expected = []
                for scope, keys, command in english[0] + english[index]:
                    for key in keys.split(" / "):
                        expected.append((key.strip("`").lower(), command, CONDITIONS[scope]))
                self.assertCountEqual(expected, [
                    (row["key"], row["command"], row["when"]) for row in preset["keys"]
                ])


if __name__ == "__main__":
    unittest.main()
