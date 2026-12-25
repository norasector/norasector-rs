use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::Path,
    str::FromStr,
};

pub fn optional(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.is_empty())
}

pub fn setting(key: &str, default: &str) -> String {
    optional(key).unwrap_or_else(|| default.to_owned())
}

pub fn number<T: FromStr>(key: &str, default: T) -> Result<T> {
    match optional(key) {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| anyhow::anyhow!("invalid {key}")),
    }
}

pub fn directory() -> String {
    setting("CONFIG_DIR", "config/example")
}

pub type Groups = BTreeMap<u32, Vec<u32>>;

#[derive(Deserialize, Serialize)]
pub struct Preset {
    pub name: String,
    pub label: String,
    #[serde(default)]
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    pub tgids: Groups,
}

#[derive(Deserialize, Serialize)]
pub struct Aircraft {
    pub label: String,
    pub r#type: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub name: String,
    pub center: [f64; 2],
    pub zoom: u8,
    pub presets: Vec<Preset>,
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
    #[serde(default)]
    pub summary_labels: BTreeMap<String, String>,
    #[serde(default)]
    pub incident_channels: BTreeMap<String, Groups>,
    #[serde(default)]
    pub layers: BTreeMap<u32, Vec<String>>,
    #[serde(default, skip_serializing)]
    pub aircraft: BTreeMap<String, Aircraft>,
    #[serde(default, skip_serializing)]
    pub summary_groups: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing)]
    pub analyzer_tgids: Vec<u32>,
}

#[derive(Deserialize, Serialize)]
pub struct System {
    pub id: u32,
    pub name: String,
    pub departments: BTreeMap<String, Department>,
}
#[derive(Deserialize, Serialize)]
pub struct Department {
    #[serde(default)]
    pub name: String,
    pub channels: Vec<Channel>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub tgid: u32,
    pub name: String,
    #[serde(default)]
    short_name: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default = "digital")]
    channel_type: String,
    #[serde(default)]
    analog: bool,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    restricted: bool,
    #[serde(default)]
    weak_signal: bool,
}
fn digital() -> String {
    "digital".into()
}

pub struct Catalog {
    pub region: Region,
    pub systems: Vec<System>,
    pub layers: BTreeMap<(u32, String), axum::body::Bytes>,
    blocked: HashSet<(u32, u32)>,
}

fn read<T: serde::de::DeserializeOwned>(dir: &Path, file: &str) -> Result<T> {
    let path = dir.join(file);
    serde_json::from_slice(&fs::read(&path).with_context(|| format!("reading {}", path.display()))?)
        .with_context(|| format!("parsing {}", path.display()))
}

impl Catalog {
    pub fn load(dir: &Path) -> Result<Self> {
        let region: Region = read(dir, "region.json")?;
        let mut systems: Vec<System> = read(dir, "systems.json")?;
        ensure!(
            !systems.is_empty() && !region.presets.is_empty(),
            "need at least one system and preset"
        );
        ensure!(
            region.center[0].abs() <= 90. && region.center[1].abs() <= 180. && region.zoom <= 19,
            "invalid center or zoom"
        );
        let mut ids = HashSet::new();
        let mut channels = HashSet::new();
        let mut blocked = HashSet::new();
        for system in &mut systems {
            let id = system.id;
            ensure!(
                id > 0 && id <= i32::MAX as u32 && ids.insert(id),
                "invalid or duplicate system {id}"
            );
            for (name, dept) in &mut system.departments {
                dept.name = name.clone();
                for c in &mut dept.channels {
                    ensure!(
                        c.tgid > 0 && c.tgid <= i32::MAX as u32 && channels.insert((id, c.tgid)),
                        "invalid or duplicate channel {id}/{}",
                        c.tgid
                    );
                    if c.short_name.is_empty() {
                        c.short_name.clone_from(&c.name);
                    }
                    if c.channel_type.eq_ignore_ascii_case("encrypted") {
                        c.encrypted = true;
                    }
                    if c.encrypted {
                        c.restricted = true;
                        blocked.insert((id, c.tgid));
                    }
                }
            }
        }
        let mut names = HashSet::new();
        let limit = number("MAXTUNEDCHANNELS", 12usize)?;
        for preset in &region.presets {
            ensure!(
                names.insert(&preset.name),
                "duplicate preset {}",
                preset.name
            );
            let mut playable = HashSet::new();
            for (&sys, list) in &preset.tgids {
                for &tg in list {
                    ensure!(
                        channels.contains(&(sys, tg)),
                        "unknown channel {sys}/{tg} in {}",
                        preset.name
                    );
                    if !blocked.contains(&(sys, tg)) {
                        playable.insert((sys, tg));
                    }
                }
            }
            ensure!(
                !playable.is_empty(),
                "no playable channels in {}",
                preset.name
            );
            ensure!(
                playable.len() <= limit,
                "preset {} exceeds MAXTUNEDCHANNELS ({limit})",
                preset.name
            );
        }
        for hex in region.aircraft.keys() {
            ensure!(
                hex.len() == 6
                    && hex
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()),
                "invalid ICAO {hex}"
            );
        }
        let mut layers = BTreeMap::new();
        for (&sys, files) in &region.layers {
            for name in files {
                ensure!(
                    ids.contains(&sys)
                        && !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                    "invalid layer {sys}/{name}"
                );
                let file = format!("{sys}-{name}.json");
                let layer: Value = read(dir, &file)?;
                for dept in layer["departments"]
                    .as_object()
                    .context("missing layer departments")?
                    .values()
                {
                    ensure!(
                        dept["name"].is_string(),
                        "missing department name in {file}"
                    );
                    for zone in dept["zones"].as_array().context("missing zones")? {
                        ensure!(
                            zone["name"].is_string()
                                && zone["geometry"]["coordinates"].is_array()
                                && matches!(
                                    zone["geometry"]["type"].as_str(),
                                    Some("Polygon" | "MultiPolygon")
                                ),
                            "bad zone in {file}"
                        );
                        if let Some(list) = zone.get("tgids") {
                            for tg in serde_json::from_value::<Vec<u32>>(list.clone())? {
                                ensure!(
                                    channels.contains(&(sys, tg)),
                                    "unknown channel {sys}/{tg} in {file}"
                                );
                            }
                        }
                    }
                }
                // The catalog is immutable until restart. Keep each validated layer in wire form.
                layers.insert((sys, name.clone()), serde_json::to_vec(&layer)?.into());
            }
        }
        Ok(Self {
            systems,
            region,
            blocked,
            layers,
        })
    }
    pub fn allowed(&self, sys: u32, tg: u32) -> bool {
        sys > 0 && tg > 0 && !self.blocked.contains(&(sys, tg))
    }
    pub fn primary(&self) -> u32 {
        self.systems[0].id
    }
}
