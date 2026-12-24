use super::*;
use crate::tuner::{Answer, Request as Offer, queue};
use uuid::Uuid;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;

pub(super) async fn offer(
    State(s): State<App>,
    headers: HeaderMap,
    Json(remote): Json<RTCSessionDescription>,
) -> Result {
    if remote.sdp.is_empty() || remote.sdp.len() > 65536 || remote.sdp_type.to_string() != "offer" {
        return Err(BAD);
    }
    let key = format!("sdp-resp-{}", Uuid::new_v4());
    let req = Offer {
        outgoing_topic: key.clone(),
        remote_sdp: remote,
        remote_addr: headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
        timestamp: Utc::now(),
        is_admin: s.keys.admin(&headers),
    };
    let topic = queue(headers.contains_key("x-beta"));
    // BLPOP must never share a multiplexed connection with ordinary commands.
    let exchange = async {
        let mut wait = s.bus.client.get_multiplexed_async_connection().await?;
        redis::pipe()
            .atomic()
            .rpush(topic, serde_json::to_string(&req)?)
            .ignore()
            .ltrim(topic, -512, -1)
            .ignore()
            .expire(topic, 20)
            .ignore()
            .query_async::<()>(&mut s.bus.write.clone())
            .await?;
        let pair: Option<(String, String)> = wait.blpop(key, 16.).await?;
        anyhow::Ok(pair)
    };
    let (_, reply) = tokio::time::timeout(Duration::from_secs(15), exchange)
        .await
        .map_err(|_| Error(StatusCode::REQUEST_TIMEOUT))??
        .ok_or(Error(StatusCode::REQUEST_TIMEOUT))?;
    let answer: Answer = serde_json::from_str(&reply)?;
    if !answer.success {
        return Err(Error(StatusCode::BAD_GATEWAY));
    }
    Ok(Json(json!(
        answer
            .local_description
            .ok_or(Error(StatusCode::BAD_GATEWAY))?
    )))
}

pub(super) async fn ice(State(s): State<App>) -> Result<impl IntoResponse> {
    let data = if let (Some(id), Some(token)) = (
        optional("CF_TURN_KEY_ID").or_else(|| optional("CFTURNKEYID")),
        optional("CF_TURN_API_TOKEN").or_else(|| optional("CFTURNAPITOKEN")),
    ) {
        s.http
            .post(format!(
                "https://rtc.live.cloudflare.com/v1/turn/keys/{id}/credentials/generate-ice-servers"
            ))
            .bearer_auth(token)
            .json(&json!({"ttl":86400}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?
    } else if optional("EXTERNALIP").as_deref() == Some("127.0.0.1") {
        json!({"iceServers":[]})
    } else {
        json!({"iceServers":[{"urls":["stun:stun.cloudflare.com:3478"]}]})
    };
    Ok(([("cache-control", "no-store")], Json(data)))
}
