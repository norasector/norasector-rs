use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{collections::HashSet, path::PathBuf};

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Recording {
    pub local_path: PathBuf,
    pub spool_path: PathBuf,
    pub server: String,
    pub transcribe_url: String,
}
#[derive(Deserialize)]
pub struct Destination {
    pub host: String,
    pub port: u16,
}
#[derive(Deserialize)]
pub struct System {
    pub id: u32,
    pub system_type: String,
    pub control_freqs: Vec<i64>,
    #[serde(default)]
    pub fallback_control_freqs: Vec<i64>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Influx {
    pub host: String,
    pub organization: String,
    pub bucket: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub influxdb: Influx,
    pub device: String,
    pub hackrf_serial: String,
    pub hackrf_filter_bandwidth: Option<u32>,
    pub lna_gain: u32,
    pub vga_gain: u32,
    pub rf_amp_enabled: Option<bool>,
    pub rtlsdr_device_index: u32,
    pub record_location: PathBuf,
    pub playback_location: PathBuf,
    pub center_freq: i64,
    pub sample_rate: u32,
    pub output_rate: usize,
    pub systems: Vec<System>,
    pub output_destinations: Vec<Destination>,
    pub recording: Option<Recording>,
}
#[derive(Clone, Copy)]
pub struct Band {
    pub center: i64,
    pub rate: u32,
    pub output: usize,
}
impl Band {
    pub fn contains(self, freq: i64) -> bool {
        self.center.abs_diff(freq) <= u64::from(self.rate / 2 - 25000)
    }
}
impl Config {
    /// The one-shot installer owns the destinations. Never replay a copied
    /// receiver configuration into its original server, metrics or capture path.
    pub fn use_home_outputs(&mut self) -> Result<()> {
        use std::env;
        if let Ok(ids) = env::var("SCANNER_SYSTEMS") {
            let known = ids
                .split(',')
                .map(str::parse::<u32>)
                .collect::<Result<HashSet<_>, _>>()?;
            for system in &self.systems {
                ensure!(
                    known.contains(&system.id),
                    "receiver system {} is missing from the scanner catalog",
                    system.id
                );
            }
        }
        let host = env::var("SCANNER_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        let http: u16 = env::var("HTTP_PORT")
            .unwrap_or_else(|_| "8090".into())
            .parse()?;
        let udp: u16 = env::var("AUDIO_PORT")
            .unwrap_or_else(|_| "8642".into())
            .parse()?;
        self.output_destinations = vec![Destination {
            host: host.clone(),
            port: udp,
        }];
        self.influxdb = Influx::default();
        self.record_location.clear();
        self.recording = Some(Recording {
            server: format!("http://{host}:{http}"),
            spool_path: PathBuf::from("spool"),
            ..Default::default()
        });
        Ok(())
    }

    pub fn band(&self) -> Band {
        Band {
            center: self.center_freq,
            rate: self.sample_rate,
            output: self.output_rate,
        }
    }
    pub fn parse(text: &str) -> Result<Self> {
        let mut c: Self = serde_yaml_ng::from_str(text)?;
        if !c.playback_location.as_os_str().is_empty() {
            c.device = "file".into();
        }
        if c.device.is_empty() {
            c.device = "hackrf".into();
        }
        ensure!(
            matches!(c.device.as_str(), "file" | "rtlsdr" | "hackrf"),
            "unknown device {}",
            c.device
        );
        if c.device == "file" {
            ensure!(
                !c.playback_location.as_os_str().is_empty(),
                "file input requires playback_location"
            );
        }
        if c.device == "hackrf" && !c.hackrf_serial.is_empty() {
            ensure!(
                c.hackrf_serial.len() == 32
                    && c.hackrf_serial.bytes().all(|b| b.is_ascii_hexdigit()),
                "hackrf_serial must be 32 hexadecimal digits"
            );
            c.hackrf_serial.make_ascii_lowercase();
        }
        let max = if c.device == "rtlsdr" {
            2_000_000
        } else {
            20_000_000
        };
        ensure!(
            c.center_freq > 0 && (200000..=max).contains(&c.sample_rate),
            "invalid center_freq or sample_rate"
        );
        ensure!(
            matches!(c.output_rate, 8000 | 12000 | 16000 | 24000 | 48000),
            "unsupported output_rate"
        );
        ensure!(!c.systems.is_empty(), "no systems configured");
        let mut coverage = c.band();
        if c.device == "hackrf"
            && let Some(bw) = c.hackrf_filter_bandwidth
        {
            // Supported analog widths up to our 20 MS/s limit. Keep the
            // input sample rate unchanged for decimation and timestamps.
            const WIDTHS: &[u32] = &[
                1_750_000, 2_500_000, 3_500_000, 5_000_000, 5_500_000, 6_000_000, 7_000_000,
                8_000_000, 9_000_000, 10_000_000, 12_000_000, 14_000_000, 15_000_000, 20_000_000,
            ];
            ensure!(
                WIDTHS.contains(&bw) && bw <= c.sample_rate,
                "unsupported hackrf_filter_bandwidth {bw} for sample rate {}",
                c.sample_rate
            );
            coverage.rate = bw;
        }
        let mut ids = HashSet::new();
        for s in &c.systems {
            ensure!(
                s.id > 0 && ids.insert(s.id),
                "invalid or duplicate system ID {}",
                s.id
            );
            ensure!(!s.control_freqs.is_empty(), "missing control frequencies");
            let mut controls = HashSet::new();
            for &f in s.control_freqs.iter().chain(&s.fallback_control_freqs) {
                ensure!(
                    controls.insert(f),
                    "duplicate control frequency {f} for system {}",
                    s.id
                );
                ensure!(
                    coverage.contains(f),
                    "control frequency {f} outside capture bandwidth"
                );
            }
        }
        Ok(c)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hackrf_filter() {
        let stock = Config::parse(include_str!("../../examples/river/radio.yaml")).unwrap();
        assert_eq!(stock.hackrf_filter_bandwidth, None);
        let hackrf = include_str!("../../examples/river/hackrf.yaml");
        let with_filter = |bw: u32| {
            hackrf.replace(
                "hackrf_filter_bandwidth: 6000000",
                &format!("hackrf_filter_bandwidth: {bw}"),
            )
        };
        let narrow = Config::parse(hackrf).unwrap();
        assert_eq!(narrow.hackrf_filter_bandwidth, Some(6_000_000));
        assert_eq!(narrow.band().rate, 12_000_000);
        for bw in [0, 3_500_000, 6_500_000, 14_000_000] {
            assert!(Config::parse(&with_filter(bw)).is_err());
        }
        // IQ playback has no analog filter to configure.
        assert!(
            Config::parse(&format!(
                "{}\nplayback_location: demo.cs8",
                with_filter(3_500_000)
            ))
            .is_ok()
        );
    }
    #[test]
    fn independent_site_controls() {
        let hackrf = include_str!("../../examples/river/hackrf.yaml");
        let with_backup = |freqs: &str| {
            hackrf.replace(
                "    control_freqs:",
                &format!("    fallback_control_freqs: [{freqs}]\n    control_freqs:"),
            )
        };
        assert!(
            Config::parse(hackrf).unwrap().systems[0]
                .fallback_control_freqs
                .is_empty()
        );
        let paired = Config::parse(&with_backup("851500000, 852500000")).unwrap();
        assert_eq!(paired.systems[0].control_freqs, [854000000, 854250000]);
        assert_eq!(
            paired.systems[0].fallback_control_freqs,
            [851500000, 852500000]
        );
        for invalid in ["854000000", "851500000,851500000", "856000000"] {
            assert!(Config::parse(&with_backup(invalid)).is_err());
        }
    }
    #[test]
    fn validation() {
        let yaml = include_str!("../../examples/river/radio.yaml");
        assert!(Config::parse(yaml).is_ok());
        for device in ["hackrf\nhackrf_serial: '123'", "file", "invalid"] {
            assert!(
                Config::parse(&yaml.replace("device: rtlsdr", &format!("device: {device}")))
                    .is_err()
            );
        }
        assert!(Config::parse(&yaml.replace("851500000", "821537500")).is_err());
        assert!(Config::parse(&yaml.replace("24000", "22050")).is_err());
    }
}
