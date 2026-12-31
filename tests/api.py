"""Contract checks against an isolated Compose stack. Writes disposable test rows."""
import json
import os
import sys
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


if sys.argv[1:] != ["offline"]:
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
if sys.argv[1:] in (["cold"], ["offline"]):
    empty = sys.argv[1]=="cold"
    for access in os.environ["CACHE_KEYS"].split(",") + [os.environ["READ_KEY"]]:
        page=request(f"/recordings/s{system}c{tg}?limit=2",access)[str(system)][str(tg)]
        assert len(page)==(0 if empty else 2)
        for channels in [str(tg),f"{tg},{tg},99999,{encrypted}"]:
            assert request(f"/api/recordings/recent?system_id={system}&tgids={channels}",access)==page
        assert request(f"/recordings/s{system}c{tg}c99999",access)[str(system)][str(tg)]==page
    if empty:
        history=os.environ["HISTORY_KEYS"].split(",")[0]
        assert request(f"/api/recordings/history?system_id={system}&tgid={tg}",history)["recordings"]
    print("Redis-only access verified:",sys.argv[1])
    sys.exit(0)

if sys.argv[1:] == ["history"]:
    public = os.environ["READ_KEY"]
    marks = dict(system_id=system, site="primary", links=[[101,102]],
                 air_held=[[101,12000,21000],[encrypted,12000,21000],[9999,15000,10000],[102,12000,0]])
    request("/api/patches", public, marks, 403)
    request("/api/patches", WRITER, marks)
    groups = request("/api/patches", public)
    assert groups == [dict(system_id=system, supergroup=101, members=[102])]
    status = request("/api/patches?status=true", public)
    assert status["patches"] == groups
    mark, = status["air_held"]
    assert mark["system_id"] == system and mark["tgid"] == 101
    assert mark["age_ms"] >= 12000 and 0 < mark["remaining_ms"] <= 21000
    del marks["air_held"]
    request("/api/patches", WRITER, marks)
    assert request("/api/patches?status=true", public)["air_held"] == []
    keys = os.environ["HISTORY_KEYS"].split(",")
    route = f"/recordings/s{system}c{tg}"
    recent = f"/api/recordings/recent?system_id={system}&tgids={tg}"
    # Use microseconds within the same second. A late call belongs between its
    # neighbors, and a retry of the same upload must never create a second row.
    ids = [str(uuid.uuid4()) for _ in range(5)]

    def upload(i):
        stamp = now.replace(microsecond=1000 + i) + timedelta(seconds=60)
        meta.update(timestamp=stamp.isoformat(), correlation_id=ids[i])
        audio = (b"--nora\r\nContent-Type: application/json\r\n\r\n" + json.dumps(meta).encode() +
                 b"\r\n--nora\r\nContent-Type: audio/m4a\r\n\r\nfixture\r\n--nora--\r\n")
        request("/recordings", WRITER, audio, mime="multipart/form-data; boundary=nora")

    def calls(api_key, offset):
        return request(route + f"?limit=500&offset={offset}", api_key)[str(system)][str(tg)]

    upload(1)
    upload(3)
    assert [r["correlation_id"] for r in calls(public,0)] == [ids[3], ids[1]]
    upload(2)
    upload(2)
    upload(0)
    request("/api/transcriptions", WRITER, dict(tx,correlation_id=ids[2],transcription="late text"))
    head = calls(public,0)
    assert [r["correlation_id"] for r in head] == [ids[3], ids[2]]
    assert head[1]["transcription"] == "late text"
    assert request(recent,public) == head
    assert calls(public,1) == head[1:]
    assert calls(keys[0],0)[:2] == head
    request("/api/transcriptions", WRITER, dict(tx,correlation_id=ids[0],transcription="archived"))
    assert calls(public,0) == head
    assert calls(keys[0],3)[0]["transcription"] == "archived"
    # Mix a warm channel and an empty one, in the same request.
    assert request(route + "c99999?limit=2", public)[str(system)] == {str(tg):head,"99999":[]}
    request(route, expect=403)
    request(recent, "wrong-key", expect=403)
    assert len(calls(public, 0)) == len(request(recent, public)) == 2
    assert len(calls(public, 1)) == 1
    assert calls(public, 2) == []
    assert calls(ADMIN, 2)
    for history in keys:
        assert calls(history, 2)
        assert len(request(recent, history)) >= 3
        assert str(encrypted) not in request(route + f"c{encrypted}", history)[str(system)]
        request("/api/transcribe/recordings", history, expect=403)
        request("/recordings", history, {}, 403)
        request("/api/transcriptions", history, {}, 403)
        request("/api/talkers/proposals", history, expect=403)
        request("/sdp", history, {}, 403)
    archive=f"/api/recordings/history?system_id={system}&tgid={tg}"
    for k in os.environ["CACHE_KEYS"].split(","):
        assert calls(k,0)==head and calls(k,2)==[]
        assert request(recent,k)==head
        assert request(recent+f",{tg},99999,{encrypted}",k)==head
        assert str(encrypted) not in request(route+f"c{encrypted}",k)[str(system)]
        request("/sdp",k,{},403)
        request("/api/talkers/aliases",k,expect=403)
        request("/api/transcribe/recordings",k,expect=403)
        request("/api/transcriptions",k,{},403)
        request("/recordings",k,{},403)
    for k in [None,public,WRITER,"invalid"]+os.environ["CACHE_KEYS"].split(","):
        request(archive,k,expect=403)
    for k in keys:
        first=request(archive+"&limit=2",k)
        assert first["recordings"]==head and first["has_more"]
        cursor=first["next_cursor"]
        older=request(archive+"&limit=2&before="+cursor,k)
        assert [r["correlation_id"] for r in older["recordings"]]==[ids[1],ids[0]]
        assert request(archive+"&since="+cursor,k)["recordings"]==head
        request(archive+"&before="+cursor+"&since="+cursor,k,expect=400)
        request(archive+"&limit=501",k,expect=400)
        request(f"/api/recordings/history?system_id={system}&tgid={encrypted}",k,expect=404)
    print("Recording access levels passed")
    sys.exit(0)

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
# The channel browser needs six-day-old traffic, but not calls older than a week.
for tgid, hours in [(102, 150), (103, 169)]:
    old = dict(system_id=system, tgid=tgid, timestamp=(now - timedelta(hours=hours)).isoformat(), length_ms=1200)
    data = (b"--nora\r\nContent-Type: application/json\r\n\r\n" + json.dumps(old).encode() +
            b"\r\n--nora\r\nContent-Type: audio/m4a\r\n\r\nfixture\r\n--nora--\r\n")
    request("/recordings", WRITER, data, mime="multipart/form-data; boundary=nora")
ages = {(r["system_id"], r["tgid"]): r["last_seen_ms"] for r in request("/activity/last-seen")}
assert ages[system, tg] < 60_000
assert 150 * 3600_000 <= ages[system, 102] < 151 * 3600_000
assert (system, 103) not in ages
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
