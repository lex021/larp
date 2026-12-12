import unittest

from model_argument_windows import Call, budget_example, scenarios, simulate


class ArgumentWindowsTest(unittest.TestCase):
    def test_disabled_prefetch_is_one_dispatch_per_call(self):
        for calls in scenarios().values():
            work = simulate(calls, 1)
            self.assertEqual((work.dispatches, work.prepared, work.unused), (len(calls), len(calls), 0))

    def test_aligned_jump_accounts_for_skipped_slots(self):
        calls = [Call(0, address) for address in [0, 16, 32, 64]]
        work = simulate(calls, 4)
        self.assertEqual((work.singles, work.windows, work.reused, work.unused), (2, 1, 1, 2))

    def test_epoch_invalidates_queued_records(self):
        calls = [Call(0, i * 16, i // 3) for i in range(4)]
        self.assertEqual(simulate(calls, 4).reused, 0)
        self.assertEqual(simulate(calls, 4).unused, 3)

    def test_five_alternating_streams_exceed_four_entry_cache(self):
        self.assertEqual(simulate(scenarios()["five-streams"], 16).dispatches, 256)


    def test_unused_prefetch_can_reserve_budget(self):
        self.assertEqual(budget_example(), (1 << 27, [1, 1], [1, 2, 0]))

    def test_adaptive_limits_prefetch_on_repeated_short_bursts(self):
        calls = scenarios()["bursts-of-four"]
        fixed = simulate(calls, 16)
        adaptive = simulate(calls, None)
        self.assertEqual((fixed.dispatches, fixed.unused), (192, 896))
        self.assertEqual((adaptive.dispatches, adaptive.unused), (192, 128))

    def test_adaptive_still_reaches_deep_windows_on_a_long_stream(self):
        work = simulate(scenarios()["sequential"], None)
        self.assertEqual((work.dispatches, work.reused, work.unused), (20, 236, 14))

    def test_adaptive_relearns_after_epoch_changes(self):
        work = simulate(scenarios()["epoch-every-eight"], None)
        self.assertEqual((work.dispatches, work.unused), (128, 192))


if __name__ == "__main__":
    unittest.main()
