use serde::{Deserialize, Deserializer};
use std::{fmt, net, str};

#[derive(Debug, Deserialize)]
pub(super) struct Config {
    pub(super) core: Core,
    pub(super) xdp: Option<XdpConfig>,
    pub(super) quic_gen: QuicGenerator,
    pub(super) mgmt_server: MgmtServer,
    pub(super) logging: Logging,
}

#[derive(Debug, Deserialize)]
pub(super) struct Core {
    // io_uring or xdp
    pub(super) kind: String,
    pub(super) num_runners: u32,
}

#[derive(Debug, Deserialize)]
pub(super) struct XdpConfig {
    pub(super) device: String,
    pub(super) bpf_program: String,
    pub(super) frame_size: u32,
    pub(super) frame_count: u32,
    pub(super) num_rx_fill_desc: u32,
    pub(super) num_tx_compl_desc: u32,
}

#[derive(Debug, Deserialize)]
pub(super) struct QuicGenerator {
    pub(super) origins: Vec<String>,
    pub(super) bind_addr4: Option<net::Ipv4Addr>,
    pub(super) bind_addr6: Option<net::Ipv6Addr>,
    #[serde(deserialize_with = "deserialize_from_str")]
    pub(super) bind_port_range: lid::net::PortRange,
}

#[derive(Debug, Deserialize)]
pub(super) struct MgmtServer {
    pub(super) bind_addr: net::IpAddr,
    pub(super) bind_port: u16,
}

#[derive(Debug, Deserialize)]
pub(super) struct Logging {
    pub(super) file_path: std::path::PathBuf,
    pub(super) max_size_mb: u32,
    pub(super) log_level: String,
}

////////////////////////////////////////////////////////////////////////////////////////////////////

fn deserialize_from_str<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: str::FromStr,
    T::Err: fmt::Display,
{
    let s = String::deserialize(d)?;
    s.parse().map_err(serde::de::Error::custom)
}

////////////////////////////////////////////////////////////////////////////////////////////////////

impl Config {
    pub(super) fn load(config_data: &str) -> anyhow::Result<Config> {
        let cfg: Config = toml::from_str(&config_data)?;
        Ok(cfg)
    }
}
