use anyhow::anyhow;
use std::net;

#[derive(Clone)]
pub struct Origin {
    pub(crate) domain_name: String,
    pub(crate) address: net::SocketAddr,
}

pub struct QuicGenerator {
    origins: Vec<Origin>,
    bind_addr4: Option<net::Ipv4Addr>,
    bind_addr6: Option<net::Ipv6Addr>,
    bind_port_range: lid::net::PortRange,
}

impl QuicGenerator {
    pub fn new(
        origins: &[Origin],
        bind_addr4: Option<net::Ipv4Addr>,
        bind_addr6: Option<net::Ipv6Addr>,
        bind_port_range: lid::net::PortRange,
    ) -> anyhow::Result<QuicGenerator> {
        let (n4, n6) = origins.iter().fold((0usize, 0usize), |acc, org| {
            (
                acc.0 + usize::from(org.address.is_ipv4()),
                acc.1 + usize::from(org.address.is_ipv6()),
            )
        });
        if n4 > 0 && bind_addr4.is_none() {
            return Err(anyhow!(
                "Ipv4 bind address needed but not provided for the QUIC generator"
            ));
        }
        if n6 > 0 && bind_addr6.is_none() {
            return Err(anyhow!(
                "Ipv6 bind address needed but not provided for the QUIC generator"
            ));
        }
        Ok(QuicGenerator {
            origins: Vec::from(origins),
            bind_addr4: bind_addr4,
            bind_addr6: bind_addr6,
            bind_port_range: bind_port_range,
        })
    }
}
