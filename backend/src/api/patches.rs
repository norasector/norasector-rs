//! Short-lived, whole-site membership snapshots. No individual radio IDs.
use super::*;
use axum::extract::Query;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    system_id: u32,
    site: String,
    links: Vec<(u16, u16)>,
    #[serde(default)]
    air_held: Vec<(u16, u64, u64)>,
}

#[derive(Deserialize)]
pub(super) struct Options {
    #[serde(default)]
    status: bool,
}

fn key(system: u32, site: &str) -> String {
    format!("p25:patches:{system}:{site}")
}

fn known(catalog: &Catalog, system: u32, id: u16) -> bool {
    let tg = u32::from(id);
    catalog.allowed(system, tg)
        && catalog
            .systems
            .iter()
            .filter(|s| s.id == system)
            .any(|sys| {
                sys.departments
                    .values()
                    .any(|dept| dept.channels.iter().any(|c| c.tgid == tg && !c.encrypted))
            })
}

fn playable(catalog: &Catalog, system: u32, links: &[(u16, u16)]) -> Option<Vec<(u16, u16)>> {
    catalog.systems.iter().find(|s| s.id == system)?;
    let known = |id| known(catalog, system, id);
    Some(
        links
            .iter()
            .copied()
            .filter(|&(sg, tg)| sg != tg && known(sg) && known(tg))
            .collect(),
    )
}

pub(super) async fn publish(State(s): State<App>, Json(data): Json<Snapshot>) -> Result {
    if !matches!(data.site.as_str(), "primary" | "fallback")
        || data.links.len() > 512
        || data.air_held.len() > 512
    {
        return Err(BAD);
    }
    let links = playable(&s.catalog, data.system_id, &data.links).ok_or(BAD)?;
    // Keep the existing links format intact for rolling upgrades. Anchor
    // relative receiver times here so neither host needs the browser's clock.
    let now = Utc::now().timestamp_millis();
    let held: Vec<_> = data
        .air_held
        .into_iter()
        .filter(|&(tg, age, left)| {
            known(&s.catalog, data.system_id, tg)
                && age <= now as u64
                && (1..=23000).contains(&left)
        })
        .map(|(tg, age, left)| (tg, now - age as i64, now + left as i64))
        .collect();
    let k = key(data.system_id, &data.site);
    let _: () = redis::pipe()
        .atomic()
        .set_ex(&k, serde_json::to_vec(&links)?, 15)
        .ignore()
        .set_ex(format!("{k}:held"), serde_json::to_vec(&held)?, 15)
        .ignore()
        .query_async(&mut s.bus.write.clone())
        .await?;
    Ok(Json(json!({"ok":true})))
}

pub(super) async fn list(State(s): State<App>, Query(opts): Query<Options>) -> Result {
    let mut keys: Vec<_> = s
        .catalog
        .systems
        .iter()
        .flat_map(|sys| ["primary", "fallback"].map(|site| key(sys.id, site)))
        .collect();
    let n = keys.len();
    if opts.status {
        for i in 0..n {
            keys.push(format!("{}:held", keys[i]));
        }
    }
    let rows: Vec<Option<String>> = redis::cmd("MGET")
        .arg(keys)
        .query_async(&mut s.bus.read.clone())
        .await?;
    let mut result = vec![];
    for (sys, sites) in s.catalog.systems.iter().zip(rows.as_chunks::<2>().0) {
        // Mirror primary site preference when both sites report a member.
        let mut owners = BTreeMap::new();
        for row in sites.iter().flatten() {
            let pairs: Vec<(u16, u16)> = serde_json::from_str(row)?;
            for (sg, tg) in playable(&s.catalog, sys.id, &pairs).unwrap_or_default() {
                owners.entry(tg).or_insert(sg);
            }
        }
        let mut groups = BTreeMap::<u16, BTreeSet<u16>>::new();
        for (tg, sg) in owners {
            groups.entry(sg).or_default().insert(tg);
        }
        for (sg, members) in groups {
            result.push(json!({"system_id":sys.id,"supergroup":sg,"members":members}));
        }
    }
    if !opts.status {
        return Ok(Json(Value::Array(result)));
    }
    let now = Utc::now().timestamp_millis();
    let mut held = BTreeMap::new();
    for (sys, sites) in s.catalog.systems.iter().zip(rows[n..].as_chunks::<2>().0) {
        for row in sites.iter().flatten() {
            let marks: Vec<(u16, i64, i64)> = serde_json::from_str(row)?;
            for (tg, first, until) in marks {
                if first <= now && now < until && known(&s.catalog, sys.id, tg) {
                    held.entry((sys.id,tg)).or_insert_with(||json!({"system_id":sys.id,"tgid":tg,"age_ms":now-first,"remaining_ms":until-now}));
                }
            }
        }
    }
    Ok(Json(
        json!({"patches":result,"air_held":held.into_values().collect::<Vec<_>>()}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_catalogued_playable_group_pairs() {
        let cat = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/example"),
        )
        .unwrap();
        let links = [(101, 102), (101, 104), (104, 103), (101, 101), (101, 12345)];
        assert_eq!(playable(&cat, 42, &links), Some(vec![(101, 102)]));
        assert_eq!(playable(&cat, 99, &links), None);
        assert!(
            serde_json::from_str::<Snapshot>(
                r#"{"system_id":42,"site":"primary","links":[],"src_id":9}"#
            )
            .is_err()
        );
    }
}
