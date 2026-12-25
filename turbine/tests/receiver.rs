//! Synthetic control and voice carriers from Go Turbine's TestP25ToUDP.
use num_complex::Complex32 as C;
use prost::Message;
use std::{f64::consts::TAU, ffi::c_void, fs, net::UdpSocket, process::Command, time::Duration};
use uuid::Uuid;

fn iq(both: bool) -> Vec<u8> {
    let frames: Vec<_> = include_str!("data/p25.dibits")
        .lines()
        .map(str::as_bytes)
        .collect();
    let carriers = [200000., -212500., 300000.].map(|freq| {
        (0..80)
            .map(|i| {
                let (s, c) = (TAU * freq * i as f64 / 1e6).sin_cos();
                C::new(c as f32, s as f32)
            })
            .collect::<Vec<_>>()
    });
    let mut phase = [C::new(1., 0.); 2];
    let mut last = usize::MAX;
    let mut raw = Vec::with_capacity(2_000_000);
    for i in 0usize..1_000_000 {
        let j = i * 4800 / 1_000_000;
        if j != last {
            for k in 0..2 {
                let d = frames[k][j % frames[k].len()] - b'0';
                phase[k] *= C::new(
                    if d & 1 == 0 { 1. } else { -1. },
                    if d & 2 == 0 { 1. } else { -1. },
                ) * std::f32::consts::FRAC_1_SQRT_2;
            }
            last = j;
        }
        let z = phase[0] * carriers[0][i % 80] + phase[1] * carriers[1][i % 80];
        // A second site advertising the same call on a distinct control.
        let z = if both {
            (z + phase[0] * carriers[2][i % 80]) * 35.
        } else {
            z * 45.
        };
        raw.extend([z.re as i8 as u8, z.im as i8 as u8]);
    }
    raw
}

#[derive(Clone, PartialEq, Message)]
struct Frame {
    #[prost(uint32, tag = "1")]
    system: u32,
    #[prost(uint32, tag = "2")]
    group: u32,
    #[prost(uint32, tag = "3")]
    source: u32,
    #[prost(uint32, tag = "4")]
    duration: u32,
    #[prost(message, optional, tag = "5")]
    ts: Option<prost_types::Timestamp>,
    #[prost(uint64, tag = "6")]
    seq: u64,
    #[prost(bytes = "vec", tag = "7")]
    opus: Vec<u8>,
}
#[link(name = "opus")]
unsafe extern "C" {
    fn opus_decoder_create(rate: i32, channels: i32, error: *mut i32) -> *mut c_void;
    fn opus_decode_float(
        dec: *mut c_void,
        data: *const u8,
        n: i32,
        out: *mut f32,
        size: i32,
        fec: i32,
    ) -> i32;
    fn opus_decoder_destroy(dec: *mut c_void);
}
#[test]
fn phase_one_to_udp() {
    run(&iq(false), 851537500, None);
}

#[test]
fn same_packets_and_recording_when_both_sites_carry_the_call() {
    let input = iq(true);
    let primary = run(&input, 851537500, None);
    let dual = run(&input, 851537500, Some(851637500));
    assert_eq!(primary, dual);
}

#[test]
fn fallback_only_audio_survives_end_of_input() {
    let input = iq(false);
    let direct = run(&input, 851537500, None);
    let backup = run(&input, 851637500, Some(851537500));
    assert_eq!(direct, backup);
}

fn run(input: &[u8], primary: i64, fallback: Option<i64>) -> (Vec<Vec<u8>>, Vec<u8>) {
    let extra = fallback
        .map(|f| format!("   fallback_control_freqs: [{f}]\n"))
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir).unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let port = socket.local_addr().unwrap().port();
    let config = dir.join("rx.yaml");
    fs::write(dir.join("iq"), input).unwrap();
    fs::write(
        &config,
        format!(
            "playback_location: iq
sample_rate: 1000000
center_freq: 851337500
output_rate: 24000
systems:
 - id: 939
   system_type: p25
   control_freqs: [{primary}]
{extra}output_destinations:
 - host: 127.0.0.1
   port: {port}
recording:
  local_path: calls
"
        ),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_turbine"))
        .current_dir(&dir)
        .args(["-debug", "-config", "rx.yaml"])
        .output()
        .unwrap();

    let logs = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{logs}");
    if let Some(f) = fallback {
        assert!(
            logs.contains(&format!("TSBK decoded frequency={f} ")),
            "{logs}"
        );
        assert_eq!(
            logs.contains("P25 fallback selected"),
            f == 851537500,
            "{logs}"
        );
    }
    let mut packets = vec![];
    let mut err = 0;
    let dec = unsafe { opus_decoder_create(24000, 1, &mut err) };
    assert_eq!(err, 0);
    let mut buf = [0u8; 4096];
    let mut pcm = [0.; 1440];
    let (mut seq, mut us, mut energy, mut last) = (0, 0, 0f32, None);
    while let Ok(n) = socket.recv(&mut buf) {
        assert_eq!(u16::from_le_bytes([buf[0], buf[1]]) as usize, n - 2);
        let f = Frame::decode(&buf[2..n]).unwrap();
        assert_eq!(
            (f.system, f.group, f.source, f.seq),
            (939, 0x1234, 0xabcdef, seq)
        );
        let ts = f.ts.unwrap();
        let stamp = ts.seconds * 1000000000 + ts.nanos as i64;
        if let Some(old) = last {
            assert!(stamp > old);
        }
        last = Some(stamp);
        let count = unsafe {
            opus_decode_float(
                dec,
                f.opus.as_ptr(),
                f.opus.len() as i32,
                pcm.as_mut_ptr(),
                1440,
                0,
            )
        };
        assert_eq!(count as i64 * 1000000 / 24000, f.duration as i64);
        energy += pcm[..count as usize].iter().map(|x| x * x).sum::<f32>();
        packets.push(f.opus);
        us += f.duration;
        seq += 1;
    }
    unsafe {
        opus_decoder_destroy(dec);
    }
    assert!(us >= 540000 && energy > 0., "{logs}");
    let mut day = dir.join("calls/939");
    for _ in 0..3 {
        day = fs::read_dir(day).unwrap().next().unwrap().unwrap().path();
    }
    let files: Vec<_> = fs::read_dir(day)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|v| v == "wav"))
        .collect();
    assert_eq!(files.len(), 1);
    let wav = &files[0];
    let timeline: serde_json::Value =
        serde_json::from_slice(&fs::read(wav.with_extension("json")).unwrap()).unwrap();
    assert_eq!(timeline["length_ms"], us / 1000);
    assert_eq!(timeline["source_ids"], serde_json::json!([0xabcdef]));
    assert_eq!(timeline["tgid"], 0x1234);
    let bytes = fs::read(wav).unwrap();
    let offset = bytes.windows(4).position(|s| s == b"fmt ").unwrap();
    assert_eq!(
        u32::from_le_bytes(bytes[offset + 12..offset + 16].try_into().unwrap()),
        8000
    );
    fs::remove_dir_all(&dir).unwrap();
    (packets, bytes)
}

/// Optional end-to-end check against the development stack. Uses the same
/// synthetic IQ as phase_one_to_udp. Only the fallback site carries the call.
#[test]
#[ignore = "requires disposable local API and NORASECTOR_API_KEY"]
fn upload_to_home() {
    use std::env;
    let http: u16 = env::var("HTTP_PORT").unwrap().parse().unwrap();
    let udp: u16 = env::var("AUDIO_PORT").unwrap().parse().unwrap();
    let dir = env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("iq"), iq(false)).unwrap();
    fs::write(
        dir.join("rx.yaml"),
        "playback_location: iq
sample_rate: 1000000
center_freq: 851337500
output_rate: 24000
systems:
  - id: 939
    system_type: p25
    control_freqs: [851637500]
    fallback_control_freqs: [851537500]
",
    )
    .unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_turbine"))
        .current_dir(&dir)
        .args(["--home", "--config", "rx.yaml"])
        .env("SCANNER_HOST", "127.0.0.1")
        .env("AUDIO_PORT", udp.to_string())
        .env("HTTP_PORT", http.to_string())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read_dir(dir.join("spool")).unwrap().count(), 0);
    let mut response: Vec<u8> = vec![];
    let mut request = curl::easy::Easy::new();
    request
        .url(&format!("http://127.0.0.1:{http}/recordings/s939c4660"))
        .unwrap();
    {
        let mut transfer = request.transfer();
        transfer
            .write_function(|data| {
                response.extend(data);
                Ok(data.len())
            })
            .unwrap();
        transfer.perform().unwrap();
    }
    let history: serde_json::Value = serde_json::from_slice(&response).unwrap();
    let call = &history["939"]["4660"][0];
    assert_eq!(call["source_ids"][0], 0xabcdef);
    assert!(call["length_ms"].as_u64().unwrap() >= 540);
    fs::remove_dir_all(dir).unwrap();
}
