"""One cycle of each optional worker with loopback-only HTTP fixtures and real Redis."""
import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import urlopen
from zoneinfo import ZoneInfo

now = datetime.now(timezone.utc)
posts = {}
counts = None
fire_times = []
air_times = []


class Fixtures(BaseHTTPRequestHandler):
    def reply(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(data if isinstance(data, bytes) else json.dumps(data).encode())

    def do_GET(self):
        if self.path.startswith("/icao/"):
            assert self.headers.get("X-Api-Key") == "test-adsb"
            assert self.path == "/icao/AB12CD"
            if counts is not None:
                air_times.append(time.monotonic())
                counts["aircraft"] += 1
                if counts["aircraft"] == 1:
                    self.send_response(429)
                    self.send_header("Retry-After", "5")
                    self.end_headers()
                    return
            self.reply({"ac": [dict(hex="ab12cd", flight=" SAMPLE ", lat=45, lon=-93, alt_baro="ground")]})
        elif self.path == "/locations":
            self.reply([dict(incident_number="F42", latitude="47.5", longitude="-122.1")])
        elif self.path == "/web":
            if counts is not None:
                fire_times.append(time.monotonic())
                counts["incidents"] += 1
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
    # Two real API processes share the disposable Redis. A 429 on the first
    # ADS-B request must pause both callers without stalling Seattle Fire.
    counts = {"aircraft": 0, "incidents": 0}
    env.update(ADSB_API_KEY="test-adsb", API_ADSB_INTERVAL="1", API_SFD_INTERVAL="1",
               DATABASE_URL="postgres://norasector:localdev@127.0.0.1:15432/norasector",
               RECORDING_DIR=tmp)
    replicas = []
    try:
        for port in (18091, 18092):
            replicas.append(subprocess.Popen(
                ["backend/target/debug/norasector", "api"], env=dict(env, HTTPPORT=str(port))))
        deadline = time.monotonic() + 12
        while counts["incidents"] < 3 and time.monotonic() < deadline:
            assert all(p.poll() is None for p in replicas)
            time.sleep(0.05)
        for port in (18091, 18092):
            with urlopen(f"http://127.0.0.1:{port}/healthz", timeout=3) as r:
                assert json.load(r)["ok"]
        assert counts["aircraft"] == 1 and counts["incidents"] >= 3, counts
        assert len(fire_times) >= 3 and fire_times[2] - fire_times[0] >= 1.9, fire_times
        while counts["aircraft"] < 2 and time.monotonic() < deadline:
            time.sleep(0.05)
        assert counts["aircraft"] == 2 and air_times[1] - air_times[0] >= 4.9, air_times
        assert any(a["callsign"] == "SAMPLE" for a in real("/api/aircraft"))
        print("Shared feed schedules and independent Retry-After verified", counts)
    finally:
        for replica in replicas:
            replica.terminate()
        for replica in replicas:
            replica.wait(timeout=5)
    server.shutdown()
    print("Worker contracts passed")
