//! ICE keys peer connections by socket address. On a dual-stack socket the
//! kernel represents an IPv4 peer as ::ffff:a.b.c.d, but ICE learned a.b.c.d
//! from SDP. Normalize incoming addresses and map them back only for the OS.
use async_trait::async_trait;
use std::{any::Any, net::SocketAddr};
use tokio::net::UdpSocket;
use webrtc::util::{Conn, Result};

pub(super) struct DualStack(pub UdpSocket);

fn destination(peer: SocketAddr) -> SocketAddr {
    match peer {
        SocketAddr::V4(v4) => SocketAddr::new(v4.ip().to_ipv6_mapped().into(), v4.port()),
        v6 => v6,
    }
}

fn canonical(peer: SocketAddr) -> SocketAddr {
    if let SocketAddr::V6(v6) = peer
        && let Some(ip) = v6.ip().to_ipv4_mapped()
    {
        return SocketAddr::new(ip.into(), peer.port());
    }
    peer
}

#[async_trait]
impl Conn for DualStack {
    async fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, SocketAddr)> {
        let (n, peer) = self.0.recv_from(buf).await?;
        Ok((n, canonical(peer)))
    }

    async fn send_to(&self, buf: &[u8], peer: SocketAddr) -> Result<usize> {
        Conn::send_to(&self.0, buf, destination(peer)).await
    }

    async fn connect(&self, peer: SocketAddr) -> Result<()> {
        Conn::connect(&self.0, destination(peer)).await
    }

    async fn recv(&self, buf: &mut [u8]) -> Result<usize> {
        Conn::recv(&self.0, buf).await
    }

    async fn send(&self, buf: &[u8]) -> Result<usize> {
        Conn::send(&self.0, buf).await
    }

    fn local_addr(&self) -> Result<SocketAddr> {
        // The mux also maps IPv4 keys when it sees an IPv6 local address.
        // Report an IPv4 wildcard to keep its address map canonical.
        let port = self.0.local_addr()?.port();
        Ok(SocketAddr::new(
            std::net::Ipv4Addr::UNSPECIFIED.into(),
            port,
        ))
    }

    fn remote_addr(&self) -> Option<SocketAddr> {
        self.0.peer_addr().ok().map(canonical)
    }

    async fn close(&self) -> Result<()> {
        Conn::close(&self.0).await
    }

    fn as_any(&self) -> &(dyn Any + Send + Sync) {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ice_peer_identity_survives_dual_stack() {
        for ip in ["192.0.2.1:1234", "[2001:db8::1]:4567"] {
            let peer = ip.parse().unwrap();
            assert!(destination(peer).is_ipv6());
            assert_eq!(canonical(destination(peer)), peer);
        }
    }
}
