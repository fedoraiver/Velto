"""Deterministic checks for the control probe. Times are monotonic milliseconds."""

from multiprocessing import Pipe
import unittest

from vst_contract import Gate, _exchange, _now_ms


class ControlContractTests(unittest.TestCase):
    def setUp(self):
        self.gate = Gate(scope=7)

    def start(self):
        hello = self.gate.start(100, 10, approved=True)
        self.assertEqual(self.gate.observe(109, hello), "accepted")
        return hello

    def test_approval_required_on_first_start_and_restart(self):
        with self.assertRaises(PermissionError):
            self.gate.start(90, 10, approved=False)
        self.start()
        request = self.gate.probe(110, 10)
        self.gate.invalidate(1)
        self.assertEqual(self.gate.observe(111, request), "stale")
        with self.assertRaises(PermissionError):
            self.gate.start(112, 10, approved=False)
        self.assertFalse(self.gate.ready)
        self.assertEqual(self.gate.generation, 1)

    def test_only_one_request_and_no_work_before_startup_ack(self):
        hello = self.gate.start(100, 10, approved=True)
        with self.assertRaises(RuntimeError):
            self.gate.probe(101, 20)
        with self.assertRaises(RuntimeError):
            self.gate.start(102, 20, approved=True)
        self.assertEqual(self.gate.observe(103, hello), "accepted")
        self.gate.probe(104, 10)
        with self.assertRaises(RuntimeError):
            self.gate.probe(105, 20)

    def test_wrong_scope_and_duplicate_cannot_complete_next_request(self):
        hello = self.gate.start(100, 10, approved=True)
        foreign = Gate(scope=8).start(100, 10, approved=True)
        self.assertEqual(self.gate.observe(101, foreign), "stale")
        self.assertEqual(self.gate.observe(102, hello), "accepted")
        first = self.gate.probe(103, 10)
        self.assertEqual(self.gate.observe(104, first), "accepted")
        second = self.gate.probe(105, 10)
        self.assertEqual(self.gate.observe(106, first), "stale")
        self.assertEqual(self.gate.observe(107, second), "accepted")
        self.assertEqual(self.gate.observe(108, second), "stale")

    def test_exact_deadline_expires_even_with_a_matching_reply(self):
        hello = self.gate.start(100, 10, approved=True)
        self.assertEqual(self.gate.observe(109), "pending")
        self.assertEqual(self.gate.observe(110, hello), "timeout")
        self.assertEqual(self.gate.observe(111, hello), "stale")
        self.assertFalse(self.gate.ready)

    def test_stale_traffic_does_not_extend_a_deadline(self):
        hello = self.start()
        request = self.gate.probe(110, 10)
        self.assertEqual(self.gate.observe(119, hello), "stale")
        self.assertEqual(self.gate.observe(120), "timeout")
        self.assertEqual(self.gate.observe(121, request), "stale")
        with self.assertRaises(RuntimeError):
            self.gate.probe(122, 10)

    def test_control_pipe_failure_invalidates_the_worker(self):
        self.start()
        request = self.gate.probe(_now_ms(), 1_000)
        parent, peer = Pipe()
        with parent, peer:
            peer.close()
            self.assertEqual(_exchange(parent, self.gate, request), "disconnected")
        self.assertFalse(self.gate.ready)
        self.assertEqual(self.gate.observe(_now_ms(), request), "stale")

    def test_previous_exit_and_replies_do_not_affect_restarted_worker(self):
        old_hello = self.start()
        old_request = self.gate.probe(110, 10)
        self.gate.invalidate(1)
        hello = self.gate.start(111, 10, approved=True)
        self.assertEqual(self.gate.observe(112, old_hello), "stale")
        self.assertFalse(self.gate.ready)
        self.assertEqual(self.gate.observe(113, hello), "accepted")
        request = self.gate.probe(114, 10)
        self.gate.invalidate(1)
        self.assertEqual(self.gate.observe(115, old_request), "stale")
        self.assertEqual(self.gate.observe(116, request), "accepted")
        self.assertTrue(self.gate.ready)

    def test_failed_handshakes_exhaust_restart_budget(self):
        for now in (100, 120):
            self.gate.start(now, 10, approved=True)
            self.assertEqual(self.gate.observe(now + 11), "timeout")
        with self.assertRaisesRegex(RuntimeError, "only one restart"):
            self.gate.start(140, 10, approved=True)

    def test_bad_frame_invalidates_current_generation(self):
        for kind in ("short", "long", "version"):
            with self.subTest(kind=kind):
                gate = Gate(scope=7)
                hello = gate.start(100, 10, approved=True)
                bad = {"short": hello[:-1], "long": hello + b"!", "version": b"VCT0" + hello[4:]}
                self.assertEqual(gate.observe(101, bad[kind]), "invalid")
                self.assertEqual(gate.observe(102, hello), "stale")
                self.assertFalse(gate.ready)

    def test_invalid_timeout_does_not_consume_a_generation(self):
        for timeout in (0, -1):
            with self.assertRaises(ValueError):
                self.gate.start(100, timeout, approved=True)
        self.assertEqual(self.gate.generation, 0)
        self.start()


if __name__ == "__main__":
    unittest.main()
