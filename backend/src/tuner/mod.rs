mod handoff;
mod hub;
mod replay;
mod session;
mod socket;
use crate::{
    bus::Bus,
    config::{Catalog, number, optional},
};
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tokio::{
    net::UdpSocket,
    task::JoinSet,
    time::{sleep, timeout},
};
use uuid::Uuid;
use webrtc::{
    api::{
        API, APIBuilder, interceptor_registry::register_default_interceptors,
        media_engine::MediaEngine, setting_engine::SettingEngine,
    },
    ice::{
        network_type::NetworkType,
        udp_mux::{UDPMuxDefault, UDPMuxParams},
        udp_network::UDPNetwork,
    },
    ice_transport::ice_candidate_type::RTCIceCandidateType,
    interceptor::registry::Registry,
    peer_connection::sdp::session_description::RTCSessionDescription,
};

pub fn queue(beta: bool) -> &'static str {
    if beta {
        "tuner:beta:sdp-requests"
    } else {
        "tuner:sdp-requests"
    }
}
// Keep the Go field names during mixed deployments.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Request {
    pub outgoing_topic: String,
    #[serde(rename = "RemoteSDP")]
    pub remote_sdp: RTCSessionDescription,
    #[serde(default)]
    pub remote_addr: String,
    pub timestamp: DateTime<Utc>,
    pub is_admin: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Answer {
    pub success: bool,
    #[serde(default)]
    pub error: String,
    pub local_description: Option<RTCSessionDescription>,
}

async fn rtc(port: u16) -> Result<API> {
    let mut settings = SettingEngine::default();
    let v4 = optional("EXTERNALIP");
    // Fly routes public UDP through a second IPv4 on the VM. A wildcard
    // socket can reply from the primary address and lose the ICE handshake.
    let fly = optional("FLY_APP_NAME").is_some();
    let v6 = if fly { None } else { optional("EXTERNALIPV6") };
    if let Some(ip) = &v4 {
        ip.parse::<std::net::Ipv4Addr>()?;
    }
    if let Some(ip) = &v6 {
        ip.parse::<std::net::Ipv6Addr>()?;
    }
    if port != 0 {
        let params = if v6.is_some() {
            UDPMuxParams::new(socket::DualStack(UdpSocket::bind(("::", port)).await?))
        } else {
            settings.set_network_types(vec![NetworkType::Udp4]);
            let host = if fly {
                "fly-global-services"
            } else {
                "0.0.0.0"
            };
            let socket = UdpSocket::bind((host, port)).await?;
            if fly {
                // Both VM addresses would map to the same external candidate.
                // Dropping the duplicate closes the shared ICE connection.
                let bound = socket.local_addr()?.ip();
                settings.set_ip_filter(Box::new(move |ip| ip == bound));
            }
            tracing::info!(addr = %socket.local_addr()?, "WebRTC UDP ready");
            UDPMuxParams::new(socket)
        };
        settings.set_udp_network(UDPNetwork::Muxed(UDPMuxDefault::new(params)));
    }
    let ips: Vec<_> = [v4, v6].into_iter().flatten().collect();
    if !ips.is_empty() {
        ensure!(port != 0, "EXTERNALIP requires UDPMUXPORT");
        settings.set_nat_1to1_ips(ips, RTCIceCandidateType::Host);
    } else {
        settings.set_include_loopback_candidate(true);
    }
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let interceptors = register_default_interceptors(Registry::new(), &mut media)?;
    Ok(APIBuilder::new()
        .with_setting_engine(settings)
        .with_media_engine(media)
        .with_interceptor_registry(interceptors)
        .build())
}

pub async fn run(bus: Bus, catalog: Arc<Catalog>) -> Result<()> {
    let max = number("MAXCONNECTIONS", 50usize)?;
    let limit = number("MAXTUNEDCHANNELS", 12usize)?;
    ensure!(max > 0 && limit > 0, "tuner limits must be positive");
    let topic = queue(number("BETAHANDLER", false)?);
    let port = number("UDPMUXPORT", 0u16)?;
    let api = Arc::new(rtc(port).await?);
    let mut handoff = if number("TUNER_HANDOFF", false)? {
        ensure!(port != 0, "tuner handoff requires UDPMUXPORT");
        Some(handoff::Handoff::new(&bus, topic, port).await?)
    } else {
        None
    };
    let hub = hub::Hub::start(bus.clone(), catalog, limit)?;
    let heartbeat = handoff.as_ref().map(|gate| gate.heartbeat.subscribe());
    let health = async {
        match heartbeat {
            Some(rx) => handoff::health(hub.clone(), rx, number("HTTPPORT", 8180u16)?).await,
            None => std::future::pending().await,
        }
    };
    let mut peers = JoinSet::new();
    tracing::info!(topic, max, "Tuner ready");
    tokio::select! {
        result = health => return result,
        result = accept(&hub, api, topic, max, &mut handoff, &mut peers) => return result,
        _ = crate::shutdown() => {}
    }

    // Stop claiming offers first. Closing the data channels causes existing
    // browsers to reconnect and resubmit their tune without waiting for ICE.
    if let Some(gate) = handoff {
        gate.release(&bus).await;
    }
    let _ = hub.events.send(hub::Event::Shutdown);
    let _ = timeout(Duration::from_secs(3), peers.join_all()).await;
    Ok(())
}

async fn accept(
    hub: &Arc<hub::Hub>,
    api: Arc<API>,
    topic: &str,
    max: usize,
    handoff: &mut Option<handoff::Handoff>,
    peers: &mut JoinSet<()>,
) -> Result<()> {
    loop {
        let mut conn = match hub.bus.client.get_multiplexed_async_connection().await {
            Ok(c) => c,
            Err(error) => {
                tracing::warn!(%error,"reconnecting queue");
                sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        loop {
            while peers.try_join_next().is_some() {}
            let result = if let Some(gate) = handoff {
                if !hub.subscribed.load(std::sync::atomic::Ordering::Relaxed) {
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
                gate.next(&mut conn, topic, peers.len() < max).await
            } else {
                if peers.len() >= max {
                    peers.join_next().await;
                    continue;
                }
                let pair: redis::RedisResult<Option<(String, String)>> =
                    conn.blpop(topic, 5.).await;
                pair.map(|v| v.map(|(_, payload)| payload))
            };
            let payload = match result {
                Ok(Some(v)) => v,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(%error, "offer queue unavailable");
                    sleep(Duration::from_secs(1)).await;
                    break;
                }
            };
            let Ok(req) = serde_json::from_str::<Request>(&payload) else {
                continue;
            };
            if (Utc::now() - req.timestamp).num_milliseconds() > 14000
                || req
                    .outgoing_topic
                    .strip_prefix("sdp-resp-")
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .is_none()
            {
                continue;
            }
            let hub = hub.clone();
            let api = api.clone();
            peers.spawn(async move {
                if let Err(error) = serve(api, hub, req).await {
                    tracing::warn!(%error,"Peer ended");
                }
            });
        }
    }
}

async fn serve(api: Arc<API>, hub: Arc<hub::Hub>, req: Request) -> Result<()> {
    let pc = api.new_peer_connection(Default::default()).await?;
    let negotiation = timeout(
        Duration::from_secs(10),
        session::negotiate(&pc, req.remote_sdp),
    )
    .await;
    let result = async {
        let (answer, session) = match negotiation {
            Ok(Ok((desc, peer))) => (
                Answer {
                    success: true,
                    error: String::new(),
                    local_description: Some(desc),
                },
                Some(peer),
            ),
            other => {
                if let Ok(Err(e)) = other {
                    tracing::warn!(%e,"SDP rejected");
                }
                (
                    Answer {
                        success: false,
                        error: "SDP negotiation failed".into(),
                        local_description: None,
                    },
                    None,
                )
            }
        };
        redis::pipe()
            .atomic()
            .rpush(&req.outgoing_topic, serde_json::to_vec(&answer)?)
            .ignore()
            .expire(&req.outgoing_topic, 20)
            .ignore()
            .query_async::<()>(&mut hub.bus.write.clone())
            .await?;
        if let Some(peer) = session {
            peer.listen(hub, req.is_admin).await?;
        }
        anyhow::Ok(())
    }
    .await;
    pc.close().await?;
    result
}
