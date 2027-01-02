"""Exercise trusted script messages in memory without launching a worker."""

import unittest

from velto_sdk import Context


class TransportTests(unittest.TestCase):
    def test_stop_sounds_preserves_scope_without_a_revision_or_edit(self):
        for args in ({}, {"track": "keys"}):
            ctx = Context({"revision": 7})
            ctx.actions.stop_sounds(**args)
            reply = ctx._response(None)
            self.assertEqual(reply["edits"], [])
            self.assertEqual(reply["actions"], [{"id": "velto.stop_sounds", "arguments": args}])

        ctx = Context({"revision": 7})
        for track in (None, "", 0):
            with self.assertRaises(ValueError):
                ctx.actions.stop_sounds(track)
        self.assertEqual(ctx._response(None)["actions"], [])


class WrapperTests(unittest.TestCase):
    def test_wrapper_queues_only_public_view_actions(self):
        ctx = Context({"revision": 7})
        ctx.ui.wrapper("parameters")
        for view in ("native", "standalone", "close"):
            ctx.ui.wrapper(view, instance="fx")
        with self.assertRaises(ValueError):
            ctx.ui.wrapper("open")
        with self.assertRaises(TypeError):
            ctx.ui.wrapper("native", hwnd=42)
        reply = ctx._response(None)
        self.assertEqual(reply["edits"], [])
        self.assertEqual(reply["actions"], [
            {"id": "plugin.wrapper_parameters", "arguments": {}},
            {"id": "plugin.wrapper_native", "arguments": {"instance": "fx"}},
            {"id": "plugin.wrapper_standalone", "arguments": {"instance": "fx"}},
            {"id": "plugin.wrapper_close", "arguments": {"instance": "fx"}},
        ])


class CollectionTests(unittest.TestCase):
    def test_package_actions_target_new_packages_without_queuing_project_edits(self):
        for action, options in (
            ("pack_project", {"media_mode": "copy"}),
            ("pack_project", {"media_mode": "copy", "preview_id": "reviewed"}),
            ("new_from_template", {"id": "template"}),
            ("recover_backup", {"id": "backup"}),
        ):
            with self.subTest(action=action, options=options):
                ctx = Context({"revision": 7})
                target = r"D:\Projects\New.veltopack"
                ctx.actions.invoke(f"velto.{action}", path=target, **options)
                self.assertEqual(ctx._response(None), {
                    "actions": [{"id": f"velto.{action}", "arguments": {"path": target, **options}}],
                    "edits": [], "logs": [], "result": None,
                })

    def test_collection_uses_the_existing_deferred_action(self):
        for options in ({}, {"media_mode": "copy"}, {"media_mode": "symlink"},
                        {"media_mode": "symlink", "preview_id": "reviewed"}):
            with self.subTest(options=options):
                ctx = Context({"revision": 7})
                ctx.actions.collect_project("Copy", **options)
                self.assertEqual(ctx._response(None), {
                    "actions": [{"id": "velto.collect_project", "arguments": {"path": "Copy", **options}}],
                    "edits": [], "logs": [], "result": None,
                })

    def test_collection_cannot_replace_the_engine_revision_or_dispatch_another_action(self):
        ctx = Context({"revision": 7})
        with self.assertRaises(ValueError):
            ctx.actions.collect_project("Copy", media_mode="move")
        for options in ({"revision": 9}, {"op": "manage_session"}, {"session_id": "other"}):
            with self.assertRaises(TypeError):
                ctx.actions.collect_project("Copy", **options)
        self.assertEqual(ctx._response(None)["actions"], [])


if __name__ == "__main__":
    unittest.main()
