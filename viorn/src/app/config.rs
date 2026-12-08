use serde::Deserialize;
use std::net;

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
}

#[derive(Debug, Deserialize)]
pub(super) struct MgmtServer {
    pub(super) addr: net::IpAddr,
    pub(super) port: u16,
}

#[derive(Debug, Deserialize)]
pub(super) struct Logging {
    pub(super) file_path: std::path::PathBuf,
    pub(super) max_size_mb: u32,
    pub(super) log_level: String,
}

////////////////////////////////////////////////////////////////////////////////////////////////////

impl Config {
    pub(super) fn load(config_data: &str) -> anyhow::Result<Config> {
        let cfg: Config = toml::from_str(&config_data)?;
        Ok(cfg)
    }
}
