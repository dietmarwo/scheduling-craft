"""Fault injection for the optional lot-sizing reference worker."""
import json
import os
import signal
import subprocess
import sys
import unittest
from threading import Event
from time import monotonic, sleep
from types import SimpleNamespace
from unittest.mock import patch

from . import lot_warm_start as warm
from .test_lot_reference import carry_fixture


class WorkerTests(unittest.TestCase):
    def test_process_failures_are_bounded_and_reaped(self):
        real_popen = subprocess.Popen
        cases = [
            ("pass", "protocol_error", 0),
            ("print('{')", "protocol_error", 0),
            ("print('{}')", "protocol_error", 0),
            ("print('{\"status\": [], \"solution\": []}')", "protocol_error", 0),
            ("print('x' * 8192)", "protocol_error", None),
            ("raise SystemExit(7)", "exit_error", 7),
            ("import time; time.sleep(30)", "time_limit", None),
            ("print('{\"status\": \"reference_unavailable\", \"solution\": null}')",
             "reference_unavailable", 0),
        ]
        if os.name == "posix":
            cases.append(("import os, signal; os.kill(os.getpid(), signal.SIGTERM)",
                          "signal", -signal.SIGTERM))

        for script, status, returncode in cases:
            with self.subTest(status=status, script=script):
                processes = []

                def launch(_command, **kwargs):
                    child = real_popen([sys.executable, "-c", script], **kwargs)
                    processes.append(child)
                    return child

                with patch.object(warm.subprocess, "Popen", side_effect=launch), \
                     patch.object(warm, "_MAX_REPLY_BYTES", 1024):
                    started = monotonic()
                    candidate, diagnostic = warm._independent_start({}, started + 0.5)
                self.assertIsNone(candidate)
                self.assertEqual(diagnostic["status"], status)
                self.assertIsNotNone(processes[0].returncode)
                self.assertEqual(diagnostic["returncode"], processes[0].returncode)
                self.assertLess(diagnostic["elapsed_s"], 1.0)
                if returncode is not None:
                    self.assertEqual(diagnostic["returncode"], returncode)

    def test_nonfinite_numbers_are_rejected_even_in_nested_payloads(self):
        for token in ("NaN", "Infinity", "-Infinity", "1e999", "-1e999"):
            with self.subTest(token=token), self.assertRaises(ValueError):
                warm._decode_reply(
                    '{"status":"witness","solution":{"quantity":' + token + '}}'
                )

    def test_worker_and_reader_share_outer_cleanup_deadline(self):
        from unittest.mock import Mock

        clock = [10.0]
        child = Mock(pid=123, returncode=None)
        reader = Mock()
        reader.is_alive.return_value = True

        def delayed_wait(*, timeout):
            self.assertAlmostEqual(timeout, 0.20)
            clock[0] += timeout
            raise subprocess.TimeoutExpired("worker", timeout)

        child.wait.side_effect = delayed_wait
        with patch.object(warm, "monotonic", side_effect=lambda: clock[0]), \
             patch.object(warm.subprocess, "Popen", return_value=child), \
             patch.object(warm, "Thread", return_value=reader), \
             patch.object(warm, "Queue") as queue, \
             patch.object(warm, "_defer_cleanup") as defer, \
             patch.object(warm.os, "killpg", create=True):
            queue.return_value.get.side_effect = warm.Empty
            candidate, diagnostic = warm._independent_start(
                {}, 10.1, cleanup_deadline=10.2
            )
        reader.join.assert_called_once_with(timeout=0)
        defer.assert_called_once_with(child, reader)
        self.assertIsNone(candidate)
        self.assertEqual(diagnostic["status"], "cleanup_error")
        self.assertTrue(diagnostic["cleanup_deferred"])

    def test_real_child_is_reaped_after_synchronous_wait_expires(self):
        real_popen = subprocess.Popen
        allow_reap = Event()
        reaped = Event()
        processes = []

        def launch(_command, **kwargs):
            child = real_popen([sys.executable, "-c", "import time; time.sleep(30)"], **kwargs)
            original_wait = child.wait
            processes.append((child, original_wait))

            def delayed_wait(timeout=None):
                if timeout is not None:
                    sleep(timeout)
                    raise subprocess.TimeoutExpired("worker", timeout)
                allow_reap.wait(2)
                code = original_wait(timeout=2)
                reaped.set()
                return code

            child.wait = delayed_wait
            return child

        try:
            with patch.object(warm.subprocess, "Popen", side_effect=launch):
                started = monotonic()
                candidate, diagnostic = warm._independent_start(
                    {}, started + 0.05, cleanup_deadline=started + 0.1
                )
            self.assertIsNone(candidate)
            self.assertEqual(diagnostic["status"], "cleanup_error")
            self.assertTrue(diagnostic["cleanup_deferred"])
            self.assertLess(diagnostic["elapsed_s"], 0.5)
            self.assertFalse(reaped.is_set())
        finally:
            allow_reap.set()
            for child, original_wait in processes:
                if not reaped.wait(2):
                    original_wait(timeout=2)
        self.assertTrue(reaped.is_set())
        self.assertIsNotNone(processes[0][0].returncode)

    def test_launch_failure_does_not_leak_private_error_text(self):
        with patch.object(warm.subprocess, "Popen", side_effect=OSError("private data")):
            candidate, diagnostic = warm._independent_start({}, monotonic() + 1)
        self.assertIsNone(candidate)
        self.assertEqual(diagnostic["status"], "launch_error")
        self.assertNotIn("private data", json.dumps(diagnostic))


class RecoveryTests(unittest.TestCase):
    def test_failure_or_checked_start_flows_through_recovery(self):
        import scheduling_craft as sc

        problem, witness = carry_fixture()
        empty = SimpleNamespace(solution=None, stop_reason="time_limit")
        retained = SimpleNamespace(solution=witness, stop_reason="move_limit")
        broken = json.loads(json.dumps(witness))
        broken["machines"][0]["periods"][0][0]["quantity"] = float("nan")

        for candidate, diagnostic_status, final, native_reject, handed_off in [
            (None, "launch_error", retained, False, None),
            (broken, "witness", retained, False, None),
            (witness, "witness", retained, True, None),
            (witness, "witness", empty, False, witness),
        ]:
            with self.subTest(status=diagnostic_status, native_reject=native_reject):
                diagnostic = dict(status=diagnostic_status)
                actual_check = sc.check
                audits = [sc.Audit(False, None, "fixture")] if native_reject else []

                def check_first(problem, candidate):
                    return audits.pop() if audits else actual_check(problem, candidate)

                with patch.object(warm, "_independent_start", return_value=(candidate, diagnostic)), \
                     patch.object(sc, "solve", side_effect=[empty, final]) as solve, \
                     patch.object(sc, "check", side_effect=check_first):
                    result = warm.solve_with_reference(problem, 1)
                self.assertEqual(solve.call_args.kwargs["initial"], handed_off)
                self.assertLess(solve.call_args.kwargs["limits"].seconds, 1)
                self.assertEqual(result["solution"], witness)
                self.assertEqual(result["objective"], 2)
                self.assertEqual(result["stop_reason"], final.stop_reason)
                if native_reject or candidate is broken:
                    self.assertEqual(diagnostic["status"], "candidate_rejected")

    def test_cleanup_error_does_not_launch_another_solver(self):
        import scheduling_craft as sc

        problem, _ = carry_fixture()
        empty = SimpleNamespace(solution=None, stop_reason="time_limit")
        diagnostic = dict(status="cleanup_error", cleanup_deferred=True)
        with patch.object(warm, "_independent_start", return_value=(None, diagnostic)), \
             patch.object(sc, "solve", return_value=empty) as solve:
            answer = warm.solve_with_reference(problem, 1)
        solve.assert_called_once()
        self.assertIsNone(answer["solution"])
        self.assertEqual(answer["reference_status"], "cleanup_error")

    def test_checked_native_probe_survives_interrupted_improvement(self):
        import scheduling_craft as sc

        problem, witness = carry_fixture()
        probe = SimpleNamespace(solution=witness, stop_reason="move_limit")
        final = SimpleNamespace(solution=None, stop_reason="cancelled")
        with patch.object(warm, "_independent_start") as external, \
             patch.object(sc, "solve", side_effect=[probe, final]) as solve:
            result = warm.solve_with_reference(problem, 1)
        external.assert_not_called()
        self.assertIsNone(solve.call_args.kwargs["initial"])
        self.assertEqual(result["solution"], witness)
        self.assertEqual(result["objective"], 2)
        self.assertEqual(result["stop_reason"], "cancelled")

    def test_checked_probe_survives_improvement_exception_or_invalid_solution(self):
        import scheduling_craft as sc

        problem, witness = carry_fixture()
        probe = SimpleNamespace(solution=witness, stop_reason="move_limit")
        broken = SimpleNamespace(solution={"machines": []}, stop_reason="time_limit")
        for failure in (RuntimeError("improvement failed"), broken):
            with self.subTest(failure=failure), \
                 patch.object(sc, "solve", side_effect=[probe, failure]):
                result = warm.solve_with_reference(problem, 1)
                self.assertEqual(result["solution"], witness)
                self.assertEqual(result["objective"], 2)
                self.assertEqual(result["stop_reason"], "improvement_error")


if __name__ == "__main__":
    unittest.main()
