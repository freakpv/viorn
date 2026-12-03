use anyhow::Context;
use aya::programs;
use std::ffi;
use std::path::Path;
//use xdp::socket::XdpSocket;

pub struct Xdp {
    // TODO
    bpf: aya::Ebpf,
    //_sock: XdpSocket,
}

impl Xdp {
    pub fn new<P: AsRef<Path>>(device: &str, ebpf_prog_path: P) -> anyhow::Result<Xdp> {
        // TODO: Get nic capabilities: HW checksums, etc and use them for the setup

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
        program.load()?;
        // TODO: default is not optimal potentially not zero copy
        program.attach(&ffi::CString::new(device)?, programs::XdpMode::Default)?;

        Ok(Xdp { bpf: bpf })
    }
}
