import unittest
from measure import Pacing


class TestPacing(unittest.TestCase):
    def test_independent_talkgroups_and_partial_frames(self):
        p = Pacing()
        p.observe((939, 1), 0, 40_000)
        p.observe((939, 2), 500, 20_000)
        p.observe((939, 2), 20_500, 40_000)
        p.observe((939, 1), 43_000, 20_000)
        p.observe((939, 1), 62_000, 40_000)
        self.assertEqual(p.errors_us, [0, 3000, 1000])
        self.assertEqual(p.summary()["abs_error_p50_ms"], 1)

    def test_gaps_remain_visible_and_reset_the_baseline(self):
        p = Pacing()
        for when in (0, 230_000, 1_000_000):
            p.observe((939, 1), when, 40_000)
        self.assertEqual(p.summary()["gaps_ge_230ms"], 2)
        self.assertIsNone(p.summary()["abs_error_p95_ms"])
        p.observe((939, 1), 1_040_000, 40_000)
        self.assertEqual(p.summary()["abs_error_p95_ms"], 0)


if __name__ == "__main__":
    unittest.main()
