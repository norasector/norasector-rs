use super::*;
use axum::extract::Query;
use sqlx::PgConnection;

pub(super) async fn aliases(State(s): State<App>) -> Result {
    let rows=sqlx::query_scalar::<_,Value>("SELECT jsonb_strip_nulls(to_jsonb(a)||jsonb_build_object('confirmed_at',confirmed_at AT TIME ZONE 'UTC'))
        FROM talker_aliases a WHERE superseded_at IS NULL ORDER BY src_id").fetch_all(&s.db).await?;
    Ok(Json(Value::Array(rows)))
}
#[derive(Deserialize)]
pub(super) struct Alias {
    #[serde(default)]
    system_id: i32,
    src_id: i32,
    alias: String,
    role: Option<String>,
    department: Option<String>,
    notes: Option<String>,
}
async fn replace(conn: &mut PgConnection, a: Alias) -> Result<()> {
    if a.system_id <= 0
        || a.src_id <= 0
        || a.alias.trim().is_empty()
        || a.alias.chars().count() > 128
    {
        return Err(BAD);
    }
    sqlx::query("UPDATE talker_aliases SET superseded_at=now() WHERE system_id=$1 AND src_id=$2 AND superseded_at IS NULL")
        .bind(a.system_id).bind(a.src_id).execute(&mut *conn).await?;
    sqlx::query("INSERT INTO talker_aliases(system_id,src_id,alias,role,department,notes) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(a.system_id).bind(a.src_id).bind(a.alias).bind(a.role).bind(a.department).bind(a.notes).execute(conn).await?;
    Ok(())
}
pub(super) async fn create(State(s): State<App>, Json(mut a): Json<Alias>) -> Result {
    if a.system_id == 0 {
        a.system_id = s.catalog.primary() as i32;
    }
    let mut tx = s.db.begin().await?;
    replace(&mut tx, a).await?;
    tx.commit().await?;
    Ok(Json(json!({"status":"created"})))
}

#[derive(Deserialize)]
pub(super) struct Filter {
    status: Option<String>,
    page: Option<u32>,
    page_size: Option<u32>,
}
pub(super) async fn list(State(s): State<App>, Query(filter): Query<Filter>) -> Result {
    let limit = filter.page_size.unwrap_or(20).clamp(1, 100) as i64;
    let offset = filter.page.unwrap_or(1).saturating_sub(1) as i64 * limit;
    let rows=sqlx::query_scalar::<_,Value>("SELECT jsonb_strip_nulls(to_jsonb(p)||jsonb_build_object(
        'created_at',created_at AT TIME ZONE 'UTC','reviewed_at',reviewed_at AT TIME ZONE 'UTC'))
        FROM talker_proposals p WHERE status=$1 ORDER BY confidence DESC,created_at DESC,id LIMIT $2 OFFSET $3")
        .bind(filter.status.as_deref().unwrap_or("pending")).bind(limit).bind(offset).fetch_all(&s.db).await?;
    Ok(Json(Value::Array(rows)))
}

#[derive(Deserialize)]
pub(super) struct Proposal {
    system_id: i32,
    src_id: i32,
    proposed_alias: String,
    proposed_role: Option<String>,
    proposed_department: Option<String>,
    confidence: f32,
    reasoning: String,
    #[serde(default)]
    evidence_recordings: Vec<Value>,
    status: Option<String>,
}
pub(super) async fn propose(State(s): State<App>, Json(proposals): Json<Vec<Proposal>>) -> Result {
    let count = proposals.len();
    let mut tx = s.db.begin().await?;
    for p in proposals {
        let status = p.status.as_deref().unwrap_or("pending");
        if !matches!(status, "pending" | "rejected")
            || p.system_id <= 0
            || p.src_id <= 0
            || p.proposed_alias.trim().is_empty()
            || !(0.0..=1.0).contains(&p.confidence)
        {
            return Err(BAD);
        }
        sqlx::query("UPDATE talker_proposals SET status='superseded',reviewed_at=now() WHERE system_id=$1 AND src_id=$2 AND status='pending'")
            .bind(p.system_id).bind(p.src_id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO talker_proposals(system_id,src_id,proposed_alias,proposed_role,proposed_department,
            confidence,reasoning,evidence_recordings,status) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(p.system_id).bind(p.src_id).bind(p.proposed_alias).bind(p.proposed_role).bind(p.proposed_department)
            .bind(p.confidence).bind(p.reasoning).bind(Value::Array(p.evidence_recordings)).bind(status).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"inserted":count})))
}
#[derive(Deserialize)]
pub(super) struct Review {
    action: String,
    notes: Option<String>,
    alias_override: Option<String>,
}
pub(super) async fn review(
    State(s): State<App>,
    Path(id): Path<i32>,
    Json(r): Json<Review>,
) -> Result {
    let status = match r.action.as_str() {
        "approve" => "approved",
        "reject" => "rejected",
        _ => return Err(BAD),
    };
    let mut tx = s.db.begin().await?;
    let (system_id,src_id,alias,role,department,current)=sqlx::query_as::<_,(i32,i32,String,Option<String>,Option<String>,String)>(
        "SELECT system_id,src_id,proposed_alias,proposed_role,proposed_department,status FROM talker_proposals WHERE id=$1 FOR UPDATE")
        .bind(id).fetch_optional(&mut *tx).await?.ok_or(MISSING)?;
    if current != "pending" {
        return Err(Error(StatusCode::CONFLICT));
    }
    sqlx::query(
        "UPDATE talker_proposals SET status=$2,reviewer_notes=$3,reviewed_at=now() WHERE id=$1",
    )
    .bind(id)
    .bind(status)
    .bind(&r.notes)
    .execute(&mut *tx)
    .await?;
    if status == "approved" {
        sqlx::query("UPDATE talker_proposals SET status='superseded',reviewed_at=now() WHERE system_id=$1 AND src_id=$2 AND status='pending'")
            .bind(system_id).bind(src_id).execute(&mut *tx).await?;
        replace(
            &mut tx,
            Alias {
                system_id,
                src_id,
                alias: r.alias_override.filter(|a| !a.is_empty()).unwrap_or(alias),
                role,
                department,
                notes: r.notes,
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"status":status})))
}
