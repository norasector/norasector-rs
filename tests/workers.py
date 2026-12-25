"""One cycle of each optional worker with loopback-only HTTP fixtures and real Redis."""
import json
import os
import shutil
import subprocess
import tempfile
import threading
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import urlopen
from zoneinfo import ZoneInfo

now = datetime.now(timezone.utc)
posts = {}


class Fixtures(BaseHTTPRequestHandler):
    def reply(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(data if isinstance(data, bytes) else json.dumps(data).encode())

    def do_GET(self):
        if self.path.startswith("/icao/"):
            assert self.headers.get("X-Api-Key") == "test-adsb"
            assert self.path == "/icao/AB12CD"
            self.reply({"ac": [dict(hex="ab12cd", flight=" SAMPLE ", lat=45, lon=-93, alt_baro="ground")]})
        elif self.path == "/locations":
            self.reply([dict(incident_number="F42", latitude="47.5", longitude="-122.1")])
        elif self.path == "/web":
            ts = now.astimezone(ZoneInfo("America/Los_Angeles")).strftime("%m/%d/%Y %I:%M:%S %p")
            self.reply(f"""<table><tr id="row_1"><td class="active">{ts}</td>
                <td>F42</td><td>1</td><td>E4 E5</td><td>Main</td><td>Fire</td></tr></table>""".encode())
        elif self.path.startswith(("/api/recordings/recent", "/api/transcribe/recordings")):
            rows = [dict(tgid=tg, system_id=42, timestamp=now.isoformat(), source_ids=[200101],
                         file_url="/media/test", transcription="Engine 1 available") for tg in [101,102]]
            self.reply(rows if "recent" in self.path else {"recordings":rows, "has_more":False})
        else:
            self.reply([])

    def do_POST(self):
        data = self.rfile.read(int(self.headers["content-length"]))
        if self.path == "/api/generate":
            prompt = json.loads(json.loads(data)["prompt"])
            if "src_id" in prompt:
                self.reply({"response": json.dumps(dict(alias="Engine 1",role="fire",department="Fire",
                                                         confidence=0.75,reasoning="explicit"))})
            else:
                self.reply({"response": "No significant incidents."})
        else:
            posts[self.path.split("?")[0]] = data
            self.reply({})


def real(path):
    with urlopen("http://127.0.0.1:18090" + path) as r:
        return json.load(r)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixtures) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}"
    shutil.copytree("config/example", tmp, dirs_exist_ok=True)
    region = Path(tmp) / "region.json"
    config = json.loads(region.read_text())
    config["aircraft"] = {"AB12CD":{"label":"Test","type":"helicopter"}}
    region.write_text(json.dumps(config))
    for mode in ["adsb","scraper","stats","summarizer","analyzer"]:
        env = dict(CONFIG_DIR=tmp, REDISHOST="127.0.0.1:16379", POLL_INTERVAL="0", BASE_URL=url,
                   SFD_API_URL=url+"/locations", SFD_WEB_URL=url+"/web", INFLUXDBHOST=url, API_URL=url,
                   API_KEY="fixture", MIN_RECORDINGS="2", OLLAMA_URL=url, ANALYZER_INTERVAL="0",
                   SUMMARIZER_INTERVAL="0", PATH=os.environ["PATH"])
        if mode == "adsb":
            env["ADSB_API_KEY"] = "test-adsb"
        subprocess.run(["backend/target/debug/norasector",mode],env=env,check=True,timeout=15)
    assert any(a["callsign"]=="SAMPLE" for a in real("/api/aircraft"))
    assert real("/api/aircraft/trails")["AB12CD"][-1]["lon"] == -93
    assert any(i["incident_id"]=="F42" and i["active"] for i in real("/incidents"))
    assert b"listener_count=" in posts["/api/v2/write"]
    assert json.loads(posts["/summary"])[0]["transcription_count"] == 2
    assert json.loads(posts["/api/talkers/proposals"])[0]["proposed_alias"] == "Engine 1"
    server.shutdown()
    print("Worker contracts passed")
