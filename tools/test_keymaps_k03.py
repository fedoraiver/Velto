"""Check the Windows keymap resources and both shortcut tables without starting Velto."""

import json
import re
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
PRESETS = {
    "reaper": ("REAPER", "REAPER 7.86"),
    "studio_one": ("Studio One", "Studio One Pro 7"),
    "pro_tools": ("Pro Tools", "Pro Tools 2025.10"),
}
WINDOW = "windowFocus && !textInputFocus && !terminalFocus"
PROJECT = WINDOW + " && hasProject"
ARRANGEMENT = PROJECT + " && arrangementFocus"
PIANO = PROJECT + " && pianoRollFocus"
CONTEXTS = {
    WINDOW: "Window",
    PROJECT: "Project",
    PROJECT + " && !playing": "Stopped or paused",
    PROJECT + " && playing": "Playing",
    ARRANGEMENT: "Arrangement",
    ARRANGEMENT + " && clipSelected": "Selected clip",
    ARRANGEMENT + " && trackSelected": "Arrangement track",
    PIANO + " && clipSelected": "Piano roll with clip",
    PIANO + " && notesSelected": "Selected notes",
    PROJECT + " && panel == curves": "Curves",
    PROJECT + " && (arrangementFocus || pianoRollFocus)": "Timeline",
    PROJECT + " && trackSelected && (arrangementFocus || panel == mixer)": "Selected track",
    PROJECT + " && ((arrangementFocus && clipSelected) || (pianoRollFocus && notesSelected))": "Clip or notes",
}
# Only the logical press keys and actions used by these three base presets.
KEY = re.compile(
    r"(?:ctrl\+)?(?:alt\+)?(?:shift\+)?(?:[a-z0-9]|f(?:[1-9]|1[0-2])|space|enter|home|up|down|"
    r"pageup|pagedown|delete|backspace|equals|openbracket|closebracket|period|escape)"
)
SYMBOLS = {"equals": "=", "openbracket": "[", "closebracket": "]", "period": "."}
ACTIONS = {"clip.delete", "note.copy", "note.cut", "note.paste", "note.delete", "curve.select_all", "midi.panic"} | {
    f"velto.{name}" for name in (
        "new open save save_as settings export import_midi undo redo play stop loop click add_track duplicate "
        "select_all deselect split_clip split_notes quantize up down octave_up octave_down piano "
        "toggle_piano toggle_mixer toggle_browser toggle_inspector toggle_mute toggle_solo toggle_snap "
        "tool_select draw erase zoom_in zoom_out fit zoom_selection close_last_floating_window"
    ).split()
}


def unique_fields(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("Duplicate JSON field")
    return fields


def load_preset(preset_id):
    path = ROOT / "assets" / "keymaps" / f"{preset_id}.json"
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)


def table_rows(filename, reference):
    source = (ROOT / "docs" / "keymaps" / filename).read_text(encoding="utf-8")
    section = source.split(f"\n## {reference}\n")[1].split("\n## ")[0]
    return re.findall(r"^\| `([^`]+)` \| ([^|]+) \| `([^`]+)` \| [^|\n]+ \|$", section, re.M)


class KeymapTests(unittest.TestCase):
    def test_versioned_base_bindings(self):
        for preset_id, (name, reference) in PRESETS.items():
            with self.subTest(preset=preset_id):
                preset = load_preset(preset_id)
                rows = preset.pop("keys")
                self.assertTrue(preset.pop("mouse"))
                self.assertEqual(preset, {
                    "schema": 1, "id": preset_id, "name": name, "version": 1,
                    "platform": "Windows", "reference": reference,
                })
                self.assertTrue(rows)
                ids = set()
                for row in rows:
                    self.assertEqual(set(row), {"id", "key", "command", "when"})
                    self.assertRegex(row["id"], rf"^{preset_id}\.[a-z][a-z0-9_]*$")
                    self.assertNotIn(row["id"], ids)
                    ids.add(row["id"])
                    self.assertIsNotNone(KEY.fullmatch(row["key"]), row)
                    self.assertIn(row["command"], ACTIONS)
                    self.assertIn(row["when"], CONTEXTS)

    def test_shared_keys_and_history(self):
        for preset_id in PRESETS:
            with self.subTest(preset=preset_id):
                bindings = {}
                for row in load_preset(preset_id)["keys"]:
                    by_context = bindings.setdefault(row["key"], {})
                    scope = CONTEXTS[row["when"]]
                    self.assertNotIn(scope, by_context)
                    by_context[scope] = row["command"]
                self.assertEqual(bindings["space"], {
                    "Stopped or paused": "velto.play", "Playing": "velto.stop",
                })
                self.assertEqual(bindings["ctrl+z"], {"Window": "velto.undo"})
                self.assertIn({"Window": "velto.redo"}, (
                    bindings.get("ctrl+y"), bindings.get("ctrl+shift+z"),
                ))
                for key, scopes in bindings.items():
                    if key != "space" and len(scopes) > 1:
                        self.assertIn(set(scopes), (
                            {"Selected clip", "Selected notes"}, {"Piano roll with clip", "Curves"},
                        ), key)
                self.assertEqual(bindings["ctrl+s"], {"Window": "velto.save"})
                self.assertEqual(bindings["ctrl+shift+s"], {"Window": "velto.save_as"})
                self.assertEqual(bindings["ctrl+c"], {"Selected notes": "note.copy"})
                self.assertEqual(bindings["ctrl+x"], {"Selected notes": "note.cut"})
                self.assertEqual(bindings["ctrl+v"], {"Piano roll with clip": "note.paste"})

    def test_zoom_keys_stay_specific_to_each_preset(self):
        for preset_id, zoom_in, zoom_out, scope in [
            ("reaper", "up", "down", "Arrangement"),
            ("studio_one", "e", "w", "Timeline"),
            ("pro_tools", "ctrl+closebracket", "ctrl+openbracket", "Timeline"),
        ]:
            with self.subTest(preset=preset_id):
                rows = {row["id"]: row for row in load_preset(preset_id)["keys"]}
                for action, key in [("zoom_in", zoom_in), ("zoom_out", zoom_out)]:
                    row = rows[f"{preset_id}.{action}"]
                    self.assertEqual((row["key"], row["command"], CONTEXTS[row["when"]]),
                                     (key, f"velto.{action}", scope))
                if preset_id == "pro_tools":
                    mixer = rows["pro_tools.mixer"]
                    self.assertEqual((mixer["key"], mixer["command"], mixer["when"]),
                                     ("ctrl+equals", "velto.toggle_mixer", WINDOW))

    def test_tables_match_every_binding(self):
        translations = {}
        for preset_id, (_, reference) in PRESETS.items():
            with self.subTest(preset=preset_id):
                rows = load_preset(preset_id)["keys"]
                english = table_rows("k03.md", reference)
                chinese = table_rows("k03.zh.md", reference)
                for row, en, zh in zip(rows, english, chinese, strict=True):
                    key = "+".join(SYMBOLS.get(part, part) for part in row["key"].split("+"))
                    self.assertEqual(
                        (en[0].lower(), en[1], en[2]), (key, CONTEXTS[row["when"]], row["command"]),
                    )
                    context_zh = translations.setdefault(en[1], zh[1])
                    self.assertEqual(zh, (en[0], context_zh, en[2]))
        self.assertEqual(len(translations), len(set(translations.values())))


if __name__ == "__main__":
    unittest.main()
