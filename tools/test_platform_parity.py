"""Offline fixtures for the native parity gate. No Rust programs are started."""

from copy import deepcopy
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import platform_parity as parity


BATCH = "integration-2.3"
BASE = {"commit": "a" * 40, "tree": "b" * 40}
ROWS = [("direct", "MAC01", "shared"), ("mix", "MAC05/RT20", "pending")]


def log(names):
    return "\n".join([
        f"running {len(names)} tests",
        *(f"test {name} ... ok" for name in names),
        f"test result: ok. {len(names)} passed; 0 failed; 0 ignored; 0 measured; "
        "54 filtered out; finished in 0.03s",
    ])


def reports():
    return [
        {**BASE, "batch": BATCH, "lane": lane, "host": host, "build": "ok",
         "scope": parity.scope(ROWS, lane),
         "results": {target: log(names) for target, names in parity.plan(lane).items()}}
        for lane, (_, _, host) in parity.HOSTS.items()
    ]


class InventoryTests(unittest.TestCase):
    def test_repository_inventory_and_both_selections(self):
        rows = parity.audit()
        self.assertTrue(rows)
        for lane in parity.HOSTS:
            selected = {f"{target}::{name}" for target, names in parity.plan(lane).items()
                        for name in names}
            self.assertEqual(selected - set(parity.cases.COMMON.values()),
                             set(parity.cases.NATIVE[lane].values()))
            self.assertTrue(set(parity.cases.COMMON.values()) <= selected)

    def test_integrated_controls_have_a_dedicated_workflow_and_keep_the_task_id(self):
        rows = {key: task for key, task, state in parity.audit() if state != "pending"}
        for key, task, groups in [
            ("score", "MAC05/SC01", ((parity.cases.COMMAND, "ImportMusicXml"),
                                   (parity.cases.ACTION, "Score"), (parity.cases.PANEL, "Score"))),
            ("retrospective", "MAC07/DS03", ((parity.cases.COMMAND, "SetRetrospectiveMidi"),
                                           (parity.cases.ACTION, "PrependMidi"))),
            ("session_view", "MAC05/DS05", ((parity.cases.ACTION, "SessionView"),
                                          (parity.cases.PANEL, "SessionView"))),
        ]:
            with self.subTest(key=key):
                self.assertEqual(rows[key], task)
                for mapping, command in groups:
                    self.assertIn(command, mapping[key].split())

    def test_new_variant_reordered_fields_and_unknown_syntax(self):
        sample = '''pub enum Command {
    #[schemars(description = "This is not a variant: Foo {},")]
    Alpha { values: Vec<u8>, other: u32 },
    Beta(Type),
    Added,
}'''
        names = parity.variants(sample, "Command")
        self.assertEqual(names, ["Alpha", "Beta", "Added"])
        for members in ("Alpha Beta", "Alpha Beta Added Removed", "Alpha Alpha Beta Added"):
            with self.subTest(members=members), self.assertRaises(ValueError):
                parity.coverage("Command", names, {"direct": members})
        for text in ("", sample + "\n" + sample, sample.replace("Added,", "variants!()")):
            with self.subTest(text=text), self.assertRaises(ValueError):
                parity.variants(text, "Command")

    def test_new_manager_and_keyboard_commands_require_coverage(self):
        manager = 'pub fn is_operation(op: &str) -> bool { matches!(op, "show" | "new") }'
        keys = 'pub const COMMANDS: &[&str] = &["layer.test", "midi.extra",];'
        self.assertEqual(parity.manager_operations(manager), ["show", "new"])
        self.assertEqual(parity.keyboard_commands(keys), ["layer.test", "midi.extra"])
        for parser, source in [(parity.manager_operations, manager), (parity.keyboard_commands, keys)]:
            with self.assertRaises(ValueError):
                parser(source.replace('"', ''))

    def test_pending_row_cannot_cover_a_missing_workflow(self):
        row = "| direct | MAC01 | shared | Connect | [Launch](../ui/src/start_page.rs) |"
        follow_up = row.replace("MAC01", "MAC01/W01").replace("shared", "pending")
        with (patch.dict(parity.cases.COMMON, {"direct": "ui::a::b"}, clear=True),
              patch.object(parity.cases, "FOLLOW_UPS", ["W01"])):
            both = row + "\n" + follow_up
            self.assertEqual(parity.inventory(both),
                             [("direct", "MAC01", "shared"), ("direct", "MAC01/W01", "pending")])
            for text in ("", row, follow_up, both + "\n" + row, both + "\n" + follow_up,
                         both.replace("W01", "W02"), both.replace("shared", "pending"),
                         both.replace("shared", "done"), both.replace("MAC01", "unknown"),
                         both.replace("start_page.rs", "missing.rs"), both.replace("Connect", "")):
                with self.subTest(text=text), self.assertRaises(ValueError):
                    parity.inventory(text)


class NativeTests(unittest.TestCase):
    def test_rejects_translated_or_cross_target_runs(self):
        mac = "aarch64-apple-darwin"
        win = "x86_64-pc-windows-msvc"
        for lane, system, machine, host in [
            ("windows-x64", "Windows", "AMD64", win), ("macos-arm64", "Darwin", "arm64", mac)
        ]:
            self.assertEqual(parity.check_host(lane, system, machine, f"host: {host}\n"), host)
        for system, machine, compiler in [("Darwin", "x86_64", mac), ("Windows", "arm64", mac),
                                           ("Darwin", "arm64", win), ("Darwin", "arm64", "")]:
            with self.assertRaises(ValueError):
                parity.check_host("macos-arm64", system, machine, f"host: {compiler}")

    def test_dirty_checkout_and_short_ids_have_no_revision(self):
        valid = "\n".join(BASE.values())
        with patch.object(parity, "command", side_effect=["", valid]):
            self.assertEqual(parity.revision(), BASE)
        for answers in [["?? unrelated"], ["", valid[:8]], ["", ""]]:
            with patch.object(parity, "command", side_effect=answers), self.assertRaises(ValueError):
                parity.revision()

    def test_discovery_requires_all_names_and_execution_uses_exact(self):
        names = ["shared::one", "shared::two"]
        listing = "\n".join(f"{name}: test" for name in names)
        with patch.object(parity, "command", side_effect=[listing, log(names)]) as command:
            parity.execute(Path("fixture"), "ui", names)
            for call in command.call_args_list:
                self.assertIn("--exact", call.args)
                self.assertNotIn("--include-ignored", call.args)
                self.assertEqual(list(call.args[-2:]), names)
                self.assertNotIn("VELTO_TEST_PORT", call.kwargs["env"])
        for selected, discovery in [([], ""), (names, ""), (names, "shared::one: test"),
                                     (names, listing.replace("two", "two_more"))]:
            with patch.object(parity, "command", return_value=discovery) as command:
                with self.assertRaises(ValueError):
                    parity.execute(Path("fixture"), "ui", selected)
                self.assertLessEqual(command.call_count, 1)

    def test_zero_ignored_partial_duplicate_or_extra_results_fail(self):
        names = ["shared::one", "shared::two"]
        good = log(names)
        parity.check_output("ui", names, good)
        for text in ("", log([]), good.replace("running 2", "running 0"),
                     good.split("test result:")[0], log(names[:1]),
                     log(names + ["extra"]), log([names[0]] * 2), good + "\n" + good,
                     good.replace("... ok", "... ignored, requires a session", 1),
                     good.replace("... ok", "... FAILED", 1), good.replace("0 ignored", "1 ignored"),
                     good.replace("2 passed", "0 passed"), good.replace("two", "two_more")):
            with self.subTest(text=text), self.assertRaises(ValueError):
                parity.check_output("ui", names, text)

    def test_locked_workspace_build_and_missing_test_artifact(self):
        with patch.object(parity, "command", return_value="") as command:
            with self.assertRaises(ValueError):
                parity.build("aarch64-apple-darwin", {"ui": ["tests::one"]})
            build, compile_tests = command.call_args_list
            for call in (build, compile_tests):
                self.assertIn("--locked", call.args)
                self.assertIn("--workspace", call.args)
                self.assertIn("aarch64-apple-darwin", call.args)
            self.assertIn("--no-run", compile_tests.args)
        with patch.object(parity, "command", side_effect=subprocess.CalledProcessError(1, "cargo")):
            with self.assertRaises(subprocess.CalledProcessError):
                parity.build("aarch64-apple-darwin", {})


class ComparisonTests(unittest.TestCase):
    def test_both_reports_must_match_each_other_and_this_checkout(self):
        pair = reports()
        parity.compare(pair[::-1], BASE, ROWS, BATCH)
        for group in ([], pair[:1], [pair[1], pair[1]], pair + pair):
            with self.assertRaises(ValueError):
                parity.compare(group, BASE, ROWS, BATCH)
        for field, value in [("commit", "c" * 40), ("tree", "c" * 40), ("commit", "a" * 8),
                             ("host", "x86_64-apple-darwin"), ("build", "failed"),
                             ("scope", {}), ("results", {}), ("results", None)]:
            for count in (1, 2):
                wrong = deepcopy(pair)
                for report in wrong[:count]:
                    report[field] = value
                with self.subTest(field=field, count=count), self.assertRaises(ValueError):
                    parity.compare(wrong, BASE, ROWS, BATCH)

    def test_batch_is_mandatory_and_cannot_be_mixed_or_replayed(self):
        for invalid in [None, "", " ", "two words", "a" * 129]:
            with self.assertRaises(ValueError):
                parity.compare(reports(), BASE, ROWS, invalid)
            with self.assertRaises(ValueError):
                parity.run("macos-arm64", BASE, ROWS, invalid)
        for field in ("batch", "commit", "tree", "lane", "host"):
            pair = reports()
            del pair[0][field]
            with self.assertRaises(ValueError):
                parity.compare(pair, BASE, ROWS, BATCH)
        pair = reports()
        with self.assertRaises(ValueError):
            parity.compare(pair, BASE, ROWS, "new-round")
        pair[1]["batch"] = "new-round"
        with self.assertRaises(ValueError):
            parity.compare(pair, BASE, ROWS, BATCH)

    def test_native_only_results_are_required_and_cannot_mask_missing_shared_tests(self):
        for i in (0, 1):
            pair = reports()
            lane = pair[i]["lane"]
            selector = next(iter(parity.cases.NATIVE[lane].values()))
            target, name = selector.split("::", 1)
            results = pair[i]["results"]
            results[target] = results[target].replace(f"test {name} ... ok", "")
            with self.assertRaises(ValueError):
                parity.compare(pair, BASE, ROWS, BATCH)
            pair = reports()
            pair[i]["results"]["ui"] = pair[i]["results"]["ui"].replace("... ok", "... ignored", 1)
            with self.assertRaises(ValueError):
                parity.compare(pair, BASE, ROWS, BATCH)
            pair = reports()
            del pair[i]["results"]["cli"]
            with self.assertRaises(ValueError):
                parity.compare(pair, BASE, ROWS, BATCH)

    def test_duplicate_report_fields_fail(self):
        with self.assertRaises(ValueError):
            json.loads('{"build":"failed","build":"ok"}', object_pairs_hook=parity.unique_object)


if __name__ == "__main__":
    result = unittest.main(exit=False).result
    if not result.testsRun or result.skipped or not result.wasSuccessful():
        raise SystemExit("Expected a complete, passing checker suite")
