use anyhow::{anyhow, Context};
use aya::programs;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::{ffi, net, sync};
use xdp::{nic, socket, umem};

const ORIGINS_IPV4_SIZE: usize = 16;
const ORIGINS_IPV6_SIZE: usize = 4;

type OriginsIpv4Entry = [u32; ORIGINS_IPV4_SIZE];
type OriginsIpv6Entry = [u128; ORIGINS_IPV6_SIZE];
type XdpQueuesVec = fastvec::SmallVec<(umem::Umem, xdp::Rings, socket::XdpSocket), 8>;

pub struct XdpConfig<'a, 'b, T: AsRef<Path>> {
    pub device: &'a str,
    pub ebpf_prog_path: T,
    pub num_instances: u32,
    pub frame_size: u32,
    pub frame_count: u32,
    pub num_rx_fill_desc: u32,
    pub num_tx_compl_desc: u32,
    pub origins: &'b [net::SocketAddr],
}

pub struct Xdp {
    bpf: sync::Arc<aya::Ebpf>,
    mem: umem::Umem,
    rings: xdp::Rings,
    sock: socket::XdpSocket,
}

impl Xdp {
    pub fn new_instances<T: AsRef<Path>>(cfg: XdpConfig<T>) -> anyhow::Result<Vec<Xdp>> {
        let device = ffi::CString::new(cfg.device)?;
        let mut bpf = Self::load_bpf_program(&device, &cfg.ebpf_prog_path)?;
        let queues = Self::setup_xdp_queues(&device, &mut bpf, &cfg)?;
        Self::set_origins(&mut bpf, cfg.origins)?;
        let bpf = sync::Arc::new(bpf);
        Ok(queues
            .into_iter()
            .map(|(mem, rings, sock)| Xdp {
                bpf: bpf.clone(),
                mem,
                rings,
                sock,
            })
            .collect())
    }

    fn load_bpf_program<P: AsRef<Path>>(
        device: &ffi::CString,
        ebpf_prog_path: P,
    ) -> anyhow::Result<aya::Ebpf> {
        let mut bpf = aya::Ebpf::load_file(&ebpf_prog_path)?;
        let program: &mut programs::Xdp = bpf
            .program_mut("xdp_redirect")
            .with_context(|| {
                format!(
                    "Missing xdp_redirect program in {}",
                    ebpf_prog_path.as_ref().display()
                )
            })?
            .try_into()?;
        program
            .load()
            .context("Failed to load xdp_redirect program")?;
        // TODO: default is not optimal potentially not zero copy
        program
            .attach(device, programs::XdpMode::Default)
            .with_context(|| {
                format!(
                    r#"Failed to attach xdp_redirect program to {} using "default" mode"#,
                    device.display()
                )
            })?;
        Ok(bpf)
    }

    fn setup_xdp_queues<T: AsRef<Path>>(
        device: &ffi::CString,
        bpf: &mut aya::Ebpf,
        cfg: &XdpConfig<T>,
    ) -> anyhow::Result<XdpQueuesVec> {
        let frame_size = match cfg.frame_size {
            2048 => Ok(umem::FrameSize::TwoK),
            4096 => Ok(umem::FrameSize::FourK),
            _ => Err(anyhow!(
                "Invalid xdp.frame_size. Only 2048 or 4096 are supported"
            )),
        }?;
        let mut xsk_map: aya::maps::XskMap<_> = bpf
            .map_mut("RX_SOCKS")
            .context("Missing RX_SOCKS map")?
            .try_into()?;
        // TODO: Get nic capabilities: HW checksums, etc and use them for the setup
        let mut queues = XdpQueuesVec::new();
        for queue_idx in 0..cfg.num_instances {
            let ifindex = nic::NicIndex::lookup_by_name(device)
                .with_context(|| format!("Failed to find network interface {}", device.display()))?
                .with_context(|| format!("Network interface {} doesn't exist", device.display()))?;

            let umem_cfg = umem::UmemCfgBuilder {
                frame_size: frame_size,
                head_room: 0,
                frame_count: cfg.frame_count,
                tx_checksum: false, // TDDO
                tx_timestamp: false,
                software_checksum: false, // TODO
            }
            .build()
            .context("Invalid UMEM configuration")?;
            // TODO: The UMem should come from huge pages
            let umem = umem::Umem::map(umem_cfg).context("Failed to allocate UMEM")?;

            let ring_cfg = xdp::RingConfigBuilder {
                rx_count: cfg.num_rx_fill_desc,
                tx_count: cfg.num_tx_compl_desc,
                fill_count: cfg.num_rx_fill_desc,
                completion_count: cfg.num_tx_compl_desc,
            }
            .build()
            .context("Invalid ring configuration")?;

            let mut builder =
                socket::XdpSocketBuilder::new().context("Failed to create AF_XDP socket")?;
            let (rings, bind_flags) = builder
                .build_rings(&umem, ring_cfg)
                .context("Failed to initialize XDP rings")?;
            //bind_flags.force_zerocopy(); // TODO: May not be supported
            let socket = builder
                .bind(ifindex, queue_idx, bind_flags)
                .context("Failed to bind AF_XDP socket")?;

            xsk_map
                .set(queue_idx, socket.as_raw_fd(), 0)
                .with_context(|| {
                    format!(
                        "Failed to insert socket for queue {} into RX_SOCKS",
                        queue_idx
                    )
                })?;

            queues.push((umem, rings, socket));
        }
        Ok(queues)
    }

    fn set_origins(bpf: &mut aya::Ebpf, origins: &[net::SocketAddr]) -> anyhow::Result<()> {
        let mut i4 = 0usize;
        let mut i6 = 0usize;
        let mut origins4 = OriginsIpv4Entry::default();
        let mut origins6 = OriginsIpv6Entry::default();
        for origin in origins.iter() {
            match origin.ip() {
                net::IpAddr::V4(origin) => {
                    if i4 >= ORIGINS_IPV4_SIZE {
                        return Err(anyhow!(
                            "Too many Ipv4 origins given. Max allowed {}",
                            ORIGINS_IPV4_SIZE
                        ));
                    }
                    origins4[i4] = origin.to_bits();
                    i4 += 1;
                }
                net::IpAddr::V6(origin) => {
                    if i6 >= ORIGINS_IPV6_SIZE {
                        return Err(anyhow!(
                            "Too many Ipv6 origins given. Max allowed {}",
                            ORIGINS_IPV6_SIZE
                        ));
                    }
                    origins6[i6] = origin.to_bits();
                    i6 += 1;
                }
            }
        }
        {
            let mut origins: aya::maps::Array<_, OriginsIpv4Entry> = bpf
                .map_mut("ORIGINS_IPV4")
                .context("Missing ORIGINS_IPV4 map")?
                .try_into()?;
            origins.set(0, &origins4, 0);
        }
        {
            let mut origins: aya::maps::Array<_, OriginsIpv6Entry> = bpf
                .map_mut("ORIGINS_IPV6")
                .context("Missing ORIGINS_IPV6 map")?
                .try_into()?;

            origins.set(0, &origins6, 0);
        }
        Ok(())
    }

    /// Placeholder packet receive API for the QUIC client.
    ///
    /// The returned packet and metadata will eventually come from an RX ring.
    pub fn recv_packet(&mut self) -> Option<(Vec<u8>, quiche::RecvInfo)> {
        None
    }

    /// Placeholder packet transmit API for the QUIC client.
    ///
    /// The packet and metadata will eventually be copied into a TX ring.
    pub fn send_packet(
        &mut self,
        _packet: &[u8],
        _send_info: quiche::SendInfo,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}
