import json
import unittest
from turbine.tools.p25_events import summarize


class P25Events(unittest.TestCase):
    def test_separates_audio_cadence_from_grant_and_mac_signaling(self):
        doc = dict(system=42, site="primary", sample_rate=1000, trigger_sample=1000,
                   start_sample=0, end_sample=70000, partial=True, records=[
                       dict(kind="control", sample=1000, freq=1, nac=1,
                            block=[0, 0, 0x81, 0, 1, 0, 7, 0, 1, 2, 0, 0]),
                       dict(kind="control", sample=9000, freq=1, nac=1,
                            block=[0, 0, 5, 0, 1, 0, 7, 0, 1, 2, 0, 0]),
                       dict(kind="mac", group=7, sample=9800, fast=False,
                            data=[128, 1, 0, 0, 7, 0, 1, 2] + [0] * 13),
                       dict(kind="voice", sample=9900, group=7, ms=80,
                            tone_ids=[32, 32, 0, 0], emergency=False),
                       dict(kind="priority_broadcast", sample=10000, group=7,
                            trigger="priority_broadcast", hz=1000, unix_ms=10000),
                       dict(kind="regroup", sample=11000, via="control",
                            command=dict(add=True, supergroup=7, members=[8])),
                   ])
        result = summarize(doc)
        evidence, = result["priority_within_3s"]
        self.assertEqual(evidence["seconds"], 9)
        self.assertEqual(evidence["grants"], {"7/priority-5": 1})
        self.assertEqual(evidence["mac_codes"], {"7/SACCH/4/01": 1})
        self.assertEqual(evidence["tone_ids"], {"7/32": 2})
        self.assertEqual(evidence["regroup"], {"7/control/add": 1})
        self.assertEqual(evidence["emergency"], {})
        self.assertEqual(result["activity"][7]["control_emergency"], 1)
        self.assertNotIn('"data"', json.dumps(result))
