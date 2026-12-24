import json
import tempfile
import unittest
from pathlib import Path
from tools.region import build, load, validate_geometry

RIVER = Path(__file__).resolve().parents[1] / "examples/river/project.json"


class Import(unittest.TestCase):
    def test_example(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "catalog"
            build(RIVER, dest)
            for file in dest.iterdir():
                self.assertEqual(load(file), load(RIVER.parents[2] / "config/example" / file.name))
            channels = load(dest / "systems.json")[0]["departments"]["River Police"]["channels"]
            self.assertTrue(channels[2]["encrypted"])
            zones = load(dest / "42-police.json")["departments"]["River Police"]["zones"]
            self.assertEqual([z["tgids"] for z in zones], [[101, 103], [102, 103]])
            with self.assertRaises(FileExistsError):
                build(RIVER, dest)

    def test_unmatched_and_unknown(self):
        with tempfile.TemporaryDirectory() as tmp:
            project = Path(tmp) / "broken.json"
            cfg = load(RIVER)
            cfg["systems"][0]["csv"] = str(RIVER.parent / "channels.csv")
            cfg["maps"][0]["file"] = str(RIVER.parent / "beats.geojson")
            for mapping in [{"North": [101]}, {"North": [99999]}]:
                cfg["maps"][0]["tgids"] = mapping
                project.write_text(json.dumps(cfg))
                with self.assertRaises(ValueError):
                    build(project, Path(tmp) / "invalid")

    def test_polygon_validation(self):
        triangle = [[1, 2], [4, 5], [0, 0], [1, 2]]
        validate_geometry(dict(type="MultiPolygon", coordinates=[[[*triangle]]]), "test")
        for ring in [triangle[:-1], [[181, 0], *triangle, [181, 0]]]:
            with self.assertRaises(ValueError):
                validate_geometry(dict(type="Polygon", coordinates=[ring]), "test")
