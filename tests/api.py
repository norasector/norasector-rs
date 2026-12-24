"""Contract checks against an isolated Compose stack. Writes disposable test rows."""
import json
import os
import uuid
from datetime import datetime, timezone, timedelta
from urllib.error import HTTPError
from urllib.request import Request, urlopen

BASE = "http://127.0.0.1:" + os.getenv("HTTP_PORT", "18090")
ADMIN = os.getenv("ADMIN_KEY", "test-admin")
WRITER = os.getenv("RECORDING_KEY", "test-recorder")


def request(route, key=None, body=None, expect=200, mime="application/json"):
    headers = {"Content-Type": mime}
    if key:
        headers["X-API-Key"] = key
    if body is not None and not isinstance(body, bytes):
        body = json.dumps(body).encode()
    try:
        with urlopen(Request(route if route.startswith("http://127.0.0.1:") else BASE + route, body, headers), timeout=8) as r:
            assert r.status == expect, (route, r.status)
            data = r.read()
            return json.loads(data) if "json" in r.headers["Content-Type"] else data
    except HTTPError as e:
        assert e.code == expect, (route, e, e.read())


assert request("/healthz")["ok"]
region = request("/api/region")
system = region["systems"][0]
channels = request(f"/systems/{system}")[0]["departments"]
encrypted = next(c["tgid"] for d in channels.values() for c in d["channels"] if c["encrypted"])
tg = region["region"]["presets"][0]["tgids"][str(system)][0]
for layer in request(f"/systems/{system}/layers"):
    assert request(f"/systems/{system}/layers/{layer}")["departments"]
request("/systems/nan", expect=400)
request("/api/talkers/proposals", expect=403)
request("/summary", body=[], expect=403)
request("/recordings", body={}, expect=403)
request("/api/transcriptions", ADMIN, {}, 403)
src = uuid.uuid4().int % 1000000000 + 1000
now = datetime.now(timezone.utc) - timedelta(seconds=30)
key = str(uuid.uuid4())
meta = dict(system_id=system, tgid=tg, timestamp=now.isoformat(), length_ms=1200,
            correlation_id=key, source_ids=[-1,src], speakers=[dict(src=src,pos=0),dict(src=0,pos=0)])
tx = dict(system_id=system,tgid=tg,correlation_id=key,transcription="test transcript",src_ids=str(src))
request("/api/transcriptions", WRITER, tx, 409)
# Turbine sends MIME types without Content-Disposition field names.
data = (b"--nora\r\nContent-Type: application/json\r\n\r\n" + json.dumps(meta).encode() +
        b"\r\n--nora\r\nContent-Type: audio/m4a\r\n\r\nfixture\r\n--nora--\r\n")
for _ in range(2):
    request("/recordings", WRITER, data, mime="multipart/form-data; boundary=nora")
request("/api/transcriptions", WRITER, tx)
listing = request(f"/recordings/s{system}c{tg}c{encrypted}")[str(system)]
assert str(encrypted) not in listing
item = listing[str(tg)][0]
assert item["source_ids"] == [src] and len(item["speakers"]) == 1
assert item["transcription"] == tx["transcription"]
assert request(item["file_url"]) == b"fixture"
assert item == request(f"/api/recordings/recent?system_id={system}&tgids={tg}")[0]
assert request("/activity/last-seen")
query = f"/api/transcribe/recordings?single_src=true&src_id_min={src}&src_id_max={src}&has_transcription=true&diverse=true"
assert len(request(query,ADMIN)["recordings"]) == 1
proposal = dict(system_id=system,src_id=src,proposed_alias="Test unit",confidence=0.88,reasoning="test")
assert request("/api/talkers/proposals",ADMIN,[proposal])["inserted"] == 1
record = next(r for r in request("/api/talkers/proposals",ADMIN) if r["src_id"] == src)
review = f"/api/talkers/proposals/{record['id']}/review"
request(review,ADMIN,dict(action="approve",alias_override="Engine 1"))
request(review,ADMIN,dict(action="reject"),409)
assert any(a["src_id"] == src and a["alias"] == "Engine 1" for a in request("/api/talkers/aliases"))
request("/api/talkers/aliases",ADMIN,dict(src_id=src,alias="Engine 2",system_id=system))
assert [a["alias"] for a in request("/api/talkers/aliases") if a["src_id"]==src] == ["Engine 2"]
request("/summary",WRITER,[dict(system_id=system,group_name="test",transcription_count=1,
        summary="OK",window_start=now.isoformat(),window_end=now.isoformat())])
assert request("/summary")[0]["summary"] == "OK"
for uri in ["/ice-servers","/incidents","/api/aircraft","/api/aircraft/trails"]:
    request(uri)
print("API contract passed")
