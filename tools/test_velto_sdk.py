"""Exercise trusted script messages in memory without launching a worker."""

import unittest

from velto_sdk import Context


class CollectionTests(unittest.TestCase):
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
