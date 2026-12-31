import tomllib
import unittest

from fly.deploy_tuner import check_port, render


TEMPLATE = """
[deploy]
strategy = "bluegreen"

[env]
TUNER_HANDOFF = "true"
UDPMUXPORT = "50000"
HTTPPORT = "8180"

[checks.tuner]
type = "http"
port = 8180
path = "/healthz"

[[services]]
protocol = "udp"
internal_port = 50000
[[services.ports]]
port = 50000
"""


def live(text=TEMPLATE):
    return {"state": "started", "config": tomllib.loads(text)}


class TunerDeploymentTests(unittest.TestCase):
    def test_one_port_per_release(self):
        self.assertEqual(render(TEMPLATE, []), TEMPLATE)
        alternate = render(TEMPLATE, [live()])
        candidate = tomllib.loads(alternate)
        self.assertEqual(check_port(candidate), 50001)
        self.assertEqual(candidate["checks"], tomllib.loads(TEMPLATE)["checks"])
        self.assertEqual(render(TEMPLATE, [live(alternate)]), TEMPLATE)

    def test_fail_closed_on_an_ambiguous_rollout(self):
        for machines in ([live(), live()], [dict(live(), state="stopped")],
                         [dict(live(), cordoned=True)],
                         [live(TEMPLATE.replace("50000", "49000"))],
                         [live(TEMPLATE.replace("udp", "tcp"))],
                         [live(TEMPLATE.replace("internal_port = 50000", "internal_port = 8181"))]):
            with self.subTest(machines=machines), self.assertRaises(ValueError):
                render(TEMPLATE, machines)
