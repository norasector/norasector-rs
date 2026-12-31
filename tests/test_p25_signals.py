import gzip
import json
from pathlib import Path
import tempfile
import unittest

from turbine.tools.p25_signals import at_time, lookup, recording, recording_end


class Signals(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.site = Path(tmp.name) / "42-primary"
        self.site.mkdir()
        self.at = at_time("2026-12-27T14:15:00-08:00")
        self.ms = int(self.at.timestamp() * 1000)

    def write(self, sequence, delta, held=False, session="first", lost=0):
        t = self.ms + delta
        path = self.site / f"signals-{t // 900000 * 900000}-{session}.jsonl.gz"
        rows = [
            dict(unix_ms=t, kind="status", held=[[7, 10000, 20000]] if held else [],
                 links=[[1, 12, 7]]),
            dict(unix_ms=t, kind="control", freq=851000000, nac=1,
                 block=[0, 0, 4, 0, 1, 0, 12, 0, 1, 2, 0, 0]),
            dict(unix_ms=t, kind="voice", group=12, src=98765432, nac=1, ms=500 if delta == 500 else 80),
        ]
        doc = dict(version=1, system=42, site="primary", session=session, sample_rate=1000,
                   sequence=sequence, records=rows, queue_drops=0, write_drops=lost)
        with gzip.open(path, "at") as f:
            f.write(json.dumps(doc) + "\n")
        return path

    def test_link_and_time(self):
        system, tg, stamp = recording(
            "https://example.test/prod/42/7/20261227T221500.000000Z.m4a?x=1")
        self.assertEqual((system, tg, stamp), (42, 7, self.at))
        with self.assertRaises(ValueError):
            recording("https://example.test/recordings")
        with self.assertRaises(ValueError):
            at_time("2026-12-27T14:15:00")
        with self.assertRaisesRegex(ValueError, "no readable"):
            lookup(self.site, stamp)

    def test_priority_split_inside_one_batch(self):
        rows = [dict(kind="voice", group=7, ms=80, unix_ms=t) for t in [80, 160, 240]]
        rows[1]["tone_onset_ms"] = 40
        self.assertEqual(recording_end(rows, [], 0, 7, 120), 120)
        self.assertEqual(recording_end(rows, [], 120, 7, 120), 240)
        self.assertEqual(recording_end(rows, [], 0, 7, 240), 240)
        self.assertIsNone(recording_end(rows, [], 0, 7, 140))

    def test_multi_member_and_boundary_with_active_patch(self):
        for i, delta in enumerate(range(-1000, 1001, 500)):
            self.write(i, delta, held=delta >= 1000)
        result = lookup(self.site, self.at, group=7, before=1, after=1, length_ms=580)
        self.assertFalse(result["partial"])
        self.assertTrue(result["air_held_overlap"])
        self.assertEqual(result["status_at_start"], dict(air_held=[], links=[[1, 12, 7]]))
        self.assertEqual(result["status_timeline"][-1]["seconds"], 1)
        self.assertEqual(result["last_voice_utc"], "2026-12-27T22:15:01.000+00:00")
        self.assertEqual(result["activity"][12]["priority_codes"], {4: 5})
        self.assertEqual(result["activity"][12]["decoded_ms"], 820)
        self.assertNotIn("98765432", json.dumps(result))
        self.assertFalse(lookup(self.site, self.at, 7, 1, 1, 500)["air_held_overlap"])
        self.assertIsNone(lookup(self.site, self.at, 7, 1, 1, 600)["air_held_overlap"])

    def test_discontinuity_and_interrupted_append(self):
        self.write(0, -1000)
        self.write(2, -500, lost=4)
        self.write(0, 0, session="second")
        path = self.write(1, 500, session="second")
        with path.open("ab") as f:
            f.write(gzip.compress(b'{"version":1')[:10])
        result = lookup(self.site, self.at, 7, 1, 1, 900)
        self.assertTrue(result["partial"])
        self.assertIsNone(result["air_held_overlap"])
        self.assertEqual(result["write_drops"], 4)
        self.assertIn("receiver session changed", result["warnings"])
        self.assertIn("missing or out-of-order batch", result["warnings"])
        self.assertIn("incomplete or invalid segment " + path.name, result["warnings"])
        self.assertGreaterEqual(result["counts"]["control"], 3)

    def test_quiet_receiver_does_not_prove_a_negative(self):
        self.write(0, 0)
        self.write(1, 4000)
        result = lookup(self.site, self.at, 7, 0, 4, 3000)
        self.assertIn("receiver status gap", result["warnings"])
        self.assertIsNone(result["air_held_overlap"])
        self.assertEqual(result["control_gaps"][0]["gap_seconds"], 4)
