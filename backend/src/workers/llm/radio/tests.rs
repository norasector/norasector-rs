use super::*;
use flate2::{Compression, write::GzEncoder};
use std::io::Write;

const START: i64 = 3 * BUCKET - 100;

fn stamp(offset: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(START + offset).unwrap()
}

fn call(group: u32, offset: i64, ms: i64) -> Value {
    json!({"system_id":42,"tgid":group,"timestamp":stamp(offset),
        "length_ms":ms,"source_ids":[471104],"transcription":"Requesting assistance"})
}

fn voice(at: i64, group: u32) -> Value {
    json!({"kind":"voice","group":group,"nac":14,"sample":at,"src":471104,
           "ms":80,"unix_ms":START+at,"emergency":false})
}

fn status(at: i64) -> Value {
    json!({"kind":"status","unix_ms":START+at,"links":[[14,11,12],[37,11,13]],
           "held":[[11,10000,1500],[12,10000,1500]]})
}

fn batch(seq: u64, records: Vec<Value>) -> Value {
    json!({"version":1,"system":42,"site":"primary","session":Uuid::nil(),
        "sequence":seq,"records":records,"queue_drops":0,"write_drops":0})
}

fn index(records: Vec<Value>) -> Journal {
    Journal::index(vec![serde_json::from_value(batch(0, records)).unwrap()])
}

fn rows(j: &Journal, calls: &[Value]) -> Vec<Value> {
    let names = HashMap::from([
        (11, "North".into()),
        (12, "South".into()),
        (13, "West".into()),
    ]);
    j.transcripts(calls, &names, stamp(0))
}

#[test]
fn merges_only_exact_audio_and_keeps_the_origin() {
    let j = index(vec![
        status(0),
        voice(80, 11),
        voice(160, 11),
        // Same speaker, wording and time on a separate on-air channel.
        voice(80, 13),
        voice(160, 13),
        // A new direct call on the member, after the inherited hold expires.
        voice(3200, 12),
    ]);
    let mut member = call(12, 0, 160);
    member["speakers"] = json!([{"src":471104,"priority_broadcast":true}]);
    let mut origin = call(11, 5, 160);
    origin["transcription"] = json!("Original dispatch");
    let got = rows(&j, &[call(12, 3120, 80), call(13, 1, 160), origin, member]);
    assert_eq!(got.len(), 3);
    assert_eq!(got[0]["channel"], "North");
    assert_eq!(got[0]["text"], "Original dispatch");
    assert_eq!(
        got[0]["radio"],
        json!({"air_held":true,"patched":true,"priority_broadcast":true})
    );
    assert!(got[1].get("radio").is_none());
    assert!(got[2].get("radio").is_none());
    assert!(!json!(got).to_string().contains("471104"));
}

#[test]
fn partial_patches_and_direct_member_audio_stay_separate() {
    let mut end = status(200);
    end["links"] = json!([]);
    end["held"] = json!([]);
    let j = index(vec![
        status(0),
        voice(80, 11),
        voice(160, 11),
        end,
        voice(280, 11),
        voice(700, 12),
        voice(780, 12),
    ]);
    let got = rows(
        &j,
        &[call(12, 620, 160), call(11, 0, 240), call(12, 0, 160)],
    );
    assert_eq!(got.len(), 3);
    assert!(got[2].get("radio").is_none());
    assert!(j.buffers(&call(12, 0, 240), 12, START + 200).is_none());
    assert!(j.buffers(&call(13, 0, 160), 13, START).is_none());
    assert!(j.buffers(&call(11, 620, 160), 11, START + 620).is_none());
}

#[test]
fn a_tone_inside_a_buffer_matches_both_sides_of_the_split() {
    let mut first_beep = voice(160, 11);
    first_beep["tone_onset_ms"] = json!(40);
    let j = index(vec![voice(80, 11), first_beep, voice(240, 11)]);
    assert_eq!(j.buffers(&call(11, 0, 120), 11, START), Some(vec![0, 1]));
    assert_eq!(
        j.buffers(&call(11, 120, 120), 11, START + 120),
        Some(vec![1, 2])
    );
    assert_eq!(j.buffers(&call(11, 0, 240), 11, START), Some(vec![0, 1, 2]));
    assert!(j.buffers(&call(11, 0, 140), 11, START).is_none());
}

#[test]
fn cadence_is_distinct_from_the_emergency_bit_and_a_single_tone() {
    let mut emergency = voice(380, 11);
    emergency["emergency"] = json!(true);
    let j = index(vec![
        voice(80, 11),
        json!({"kind":"tone","sample":80,"nac":14,"group":11,"hz":1000}),
        emergency,
        json!({"kind":"priority_broadcast","sample":380,"nac":4,"group":11,"hz":1000}),
        voice(680, 11),
        json!({"kind":"priority_broadcast","sample":680,"nac":14,"group":11,"hz":1000}),
    ]);
    let got = rows(&j, &[call(11, 600, 80), call(11, 300, 80), call(11, 0, 80)]);
    assert!(got[0].get("radio").is_none());
    assert_eq!(got[1]["radio"], json!({"emergency_bit":true}));
    assert_eq!(got[2]["radio"], json!({"priority_broadcast":true}));
}

#[test]
fn metadata_survives_without_the_journal_and_only_positive_evidence_is_sent() {
    let mut a = call(11, 0, 160);
    a["speakers"] = json!([{"src":471104,"priority_broadcast":false},
        {"src":111112,"priority_broadcast":true,"tag":"Test speaker"}]);
    let got = rows(
        &Journal::default(),
        &[call(12, 0, 160), a, call(13, -2, 160)],
    );
    assert_eq!(got.len(), 2);
    assert_eq!(
        got[0],
        json!({"channel":"North","timestamp":stamp(0),
        "text":"Requesting assistance","radio":{"priority_broadcast":true}})
    );
    assert!(got[1].get("radio").is_none());
}

#[test]
fn rejects_stale_status_wrong_source_and_mismatched_lengths() {
    let mut expired = status(0);
    expired["held"] = json!([[11, 13000, 10]]);
    let j = index(vec![expired, voice(80, 11), voice(2000, 11)]);
    let got = rows(&j, &[call(11, 1920, 80), call(11, 0, 80)]);
    assert_eq!(got[0]["radio"], json!({"patched":true}));
    assert!(got[1].get("radio").is_none());
    let mut mismatch = call(11, 0, 80);
    mismatch["source_ids"] = json!([101]);
    let got = rows(&j, &[mismatch, call(11, 0, 140), call(11, 26, 80)]);
    assert_eq!(got.len(), 3);
    assert!(got.iter().all(|r| r.get("radio").is_none()));
}

fn member(b: &Value) -> Vec<u8> {
    let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
    writeln!(writer, "{b}").unwrap();
    writer.finish().unwrap()
}

#[test]
fn reads_gzip_members_across_rotation_and_pauses_but_never_across_drops() {
    let root = std::env::temp_dir().join(format!("blotter-{}", Uuid::new_v4()));
    let dir = root.join("42-primary");
    fs::create_dir_all(&dir).unwrap();
    let path = |n| dir.join(format!("signals-{}-{}.jsonl.gz", n * BUCKET, Uuid::nil()));
    fs::write(path(2), member(&batch(1, vec![voice(80, 11)]))).unwrap();
    let mut partial = member(&batch(4, vec![voice(1520, 11)]));
    partial.truncate(partial.len() - 3);
    let mut middle = batch(2, vec![status(1300)]);
    let last = batch(3, vec![voice(1440, 11)]);
    let put = |b: &Value| {
        fs::write(
            path(3),
            [member(b), member(&last), partial.clone()].concat(),
        )
        .unwrap()
    };
    let read = || Journal::read(&dir, 42, START, START + 1800).unwrap();
    put(&middle);
    let j = read();
    assert_eq!(j.voice.len(), 2);
    assert_eq!(rows(&j, &[call(11, 0, 160)])[0]["radio"]["air_held"], true);
    middle["queue_drops"] = json!(2);
    put(&middle);
    assert!(read().buffers(&call(11, 0, 160), 11, START).is_none());
    middle["system"] = json!(43);
    put(&middle);
    assert!(Journal::read(&dir, 42, START, START + 1800).is_err());
    fs::remove_dir_all(root).unwrap();
}
