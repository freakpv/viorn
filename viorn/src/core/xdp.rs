use anyhow::Context;
use aya::programs;
use std::ffi;
use std::os::fd::AsRawFd;
use std::path::Path;
use xdp::{nic, socket, umem};

type XdpQueuesVec = fastvec::SmallVec<(umem::Umem, xdp::Rings, socket::XdpSocket), 8>;

pub struct Xdp {
    // TODO
    bpf: aya::Ebpf,
    queues: XdpQueuesVec,
}

impl Xdp {
    pub fn new<P: AsRef<Path>>(
        device: &str,
        ebpf_prog_path: P,
        nqueues: u32,
    ) -> anyhow::Result<Xdp> {
        let device = ffi::CString::new(device)?;
        let mut bpf = Self::load_bpf_program(&device, ebpf_prog_path)?;
        let queues = Self::setup_xdp_queues(&device, &mut bpf, nqueues)?;
        Ok(Xdp {
            bpf: bpf,
            queues: queues,
        })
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

    fn setup_xdp_queues(
        device: &ffi::CString,
        bpf: &mut aya::Ebpf,
        nqueues: u32,
    ) -> anyhow::Result<XdpQueuesVec> {
        let mut xsk_map: aya::maps::XskMap<_> = bpf
            .map_mut("RX_SOCKS")
            .context("Missing RX_SOCKS map")?
            .try_into()?;
        // TODO: Get nic capabilities: HW checksums, etc and use them for the setup
        let mut queues = XdpQueuesVec::new();
        for queue_idx in 0..nqueues {
            let ifindex = nic::NicIndex::lookup_by_name(device)
                .with_context(|| format!("Failed to find network interface {}", device.display()))?
                .with_context(|| format!("Network interface {} doesn't exist", device.display()))?;

            let umem_cfg = umem::UmemCfgBuilder {
                frame_size: umem::FrameSize::TwoK,
                head_room: 0u32,
                frame_count: 8192u32,
                tx_checksum: false, // TDDO
                tx_timestamp: false,
                software_checksum: false, // TODO
            }
            .build()
            .context("Invalid UMEM configuration")?;
            let umem = umem::Umem::map(umem_cfg).context("Failed to allocate UMEM")?;

            let ring_cfg = xdp::RingConfigBuilder {
                rx_count: 2048u32,
                tx_count: 2048u32,
                fill_count: 2048u32,
                completion_count: 2048u32,
            }
            .build()
            .context("Invalid ring configuration")?;

            let mut builder =
                socket::XdpSocketBuilder::new().context("Failed to create AF_XDP socket")?;
            let (rings, mut bind_flags) = builder
                .build_rings(&umem, ring_cfg)
                .context("Failed to initialize XDP rings")?;
            bind_flags.force_zerocopy();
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
}
