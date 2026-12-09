//! Helpers of the iroh tests and the connection benchmark.

use std::time::Duration;

use airc_net::PeerAddr;
use airc_net::iroh::Transport;

/// Longest wait for a datagram or an endpoint.
pub const WAIT: Duration = Duration::from_secs(30);

/// The endpoint's address with its socket addresses moved to the loopback
/// interface. The macOS application firewall asks for approval, per test
/// binary, before it lets traffic in on other interfaces.
pub fn local(transport: &Transport) -> PeerAddr {
    let mut addr = transport.addr();
    for socket in &mut addr.direct {
        socket.set_ip(if socket.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    addr.direct.sort();
    addr.direct.dedup();
    addr
}
