//! Where to listen, resolved from the environment.

use std::net::{Ipv6Addr, SocketAddr};

/// The port used when neither `TASKDECK_ADDR` nor `PORT` is set.
pub const DEFAULT_PORT: u16 = 8080;

/// Picks the address to listen on.
///
/// In order: an explicit `addr` (from `--addr` or `TASKDECK_ADDR`), then the
/// `PORT` variable that hosts such as Railway set, then [`DEFAULT_PORT`]. The
/// host defaults to `[::]`, which accepts both IPv4 and IPv6 (Railway's private
/// network is IPv6-only).
pub fn listen_addr(addr: Option<SocketAddr>, port_var: Option<&str>) -> Result<SocketAddr, String> {
    if let Some(addr) = addr {
        return Ok(addr);
    }
    let port = match port_var {
        Some(port) => port
            .parse()
            .map_err(|_| format!("PORT must be a port number, got `{port}`"))?,
        None => DEFAULT_PORT,
    };
    Ok(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_addr_wins_then_port_then_default() {
        let explicit: SocketAddr = "127.0.0.1:9000".parse().unwrap();
        assert_eq!(listen_addr(Some(explicit), Some("1234")).unwrap(), explicit);
        assert_eq!(listen_addr(None, Some("1234")).unwrap().port(), 1234);
        assert_eq!(listen_addr(None, None).unwrap().port(), DEFAULT_PORT);
        assert!(listen_addr(None, Some("http")).is_err());
    }
}
