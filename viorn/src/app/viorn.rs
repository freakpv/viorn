use super::config::Config;
use crate::{app, core};
use anyhow::{anyhow, Context};
use lid::{dns, log, signal};
use std::{iter, net, path::Path, thread};

// TODO: Remove the example code
// let mut mem = [0u8; 1024];
// let alloc = lid::alloc::BumpAllocator::with_upstream(&mut mem, std::alloc::System);
// let _: Vec<i32, lid::alloc::BumpAllocator> = Vec::new_in(alloc);

const LOG_QUEUE_SIZE: usize = 1024;
const MAX_REM_FILE_SIZE: u64 = 100 * 1024 * 1024u64;

enum Runtime {
    Xdp(Vec<core::Xdp>),
    IoUring(Vec<core::IoUring>),
}

pub struct Viorn {
    runtime: Runtime,
    generators: Vec<core::QuicGenerator>, // TODO: Custom allocator
    logger: log::Logger,
    sig_sub: signal::Subscriber,
}

impl Viorn {
    pub fn new<P: AsRef<Path>>(config_path: P) -> anyhow::Result<Viorn> {
        let sig_sub = signal::subscribe(&[signal::SIGINT, signal::SIGTERM])?;

        let config = Self::load_config(config_path)?;

        let logger = Self::create_logger(&config)?;

        let resolved_origins = Self::resolve_origins(&config.quic_gen.origins)?;

        let origins = Self::create_origins(&config.quic_gen.origins, &resolved_origins);

        let runtime = Self::create_runtime(&config, &resolved_origins)?;

        let generators =
            Self::create_generators(&config.quic_gen, config.core.num_runners as usize, &origins)?;

        Ok(Viorn {
            runtime: runtime,
            generators: generators,
            logger: logger,
            sig_sub: sig_sub,
        })
    }

    fn load_config<P: AsRef<Path>>(config_path: P) -> anyhow::Result<Config> {
        std::fs::read_to_string(&config_path)
            .with_context(|| format!("Failed to read config {}", config_path.as_ref().display()))
            .and_then(|config_data| Config::load(&config_data))
    }

    fn create_logger(config: &Config) -> anyhow::Result<log::Logger> {
        let log_level = config
            .logging
            .log_level
            .parse()
            .map_err(anyhow::Error::msg)?;
        let max_file_size = config.logging.max_size_mb as u64 * 1024 * 1024;
        let rem_file_size = std::cmp::min(MAX_REM_FILE_SIZE, (5 * max_file_size) / 100);
        let sliding_log = log::SlidingLogFile::open(
            config.logging.file_path.as_path(),
            max_file_size,
            rem_file_size,
        )
        .with_context(|| {
            format!(
                "Failed to open log file {}",
                config.logging.file_path.display()
            )
        })?;
        Ok(log::Logger::new(
            log_level,
            LOG_QUEUE_SIZE,
            [Box::new(sliding_log) as Box<dyn log::LogSink>],
        ))
    }

    fn resolve_origins(origins: &[String]) -> anyhow::Result<Vec<net::SocketAddr>> {
        let mut ret = Vec::<net::SocketAddr>::new();
        // Intentionally use only the first resolve result.
        // They should be ordered by preference and the first should be the most preferred one.
        // This could mean that we'll use IPv4 instead of IPv6 for some origins which resolve
        // in both ways. This could be fixed later.
        for origin in origins.iter() {
            let mut resolved = dns::resolve(origin).map_err(anyhow::Error::msg)?;
            // There must be at least one address otherwise the resolve call returns an error
            ret.push(resolved.next().unwrap());
        }
        Ok(ret)
    }

    fn create_origins(
        raw_origins: &[String],
        resolved_origins: &[net::SocketAddr],
    ) -> Vec<core::Origin> {
        // At the point when this function is called we know that each entry of the raw origins
        // have been parsed successfully i.e. it contains ':' delimiter for sure and thus "unwrap".
        // We also know that the `resolved_origins` have been produced from the raw ones and thus
        // their count should be equal.
        assert!(raw_origins.len() == resolved_origins.len());
        std::iter::zip(raw_origins, resolved_origins)
            .map(|pair| core::Origin {
                domain_name: pair.0.split_once(':').unwrap().0.to_string(),
                address: *pair.1,
            })
            .collect()
    }

    fn create_runtime(config: &Config, origins: &[net::SocketAddr]) -> anyhow::Result<Runtime> {
        return match config.core.kind.as_str() {
            "xdp" => {
                if let Some(ref cfg) = config.xdp {
                    let xdp = core::Xdp::new_instances(core::XdpConfig {
                        device: &cfg.device,
                        ebpf_prog_path: &cfg.bpf_program,
                        num_instances: config.core.num_runners,
                        frame_size: cfg.frame_size,
                        frame_count: cfg.frame_count,
                        num_rx_fill_desc: cfg.num_rx_fill_desc,
                        num_tx_compl_desc: cfg.num_tx_compl_desc,
                        origins: origins,
                    })?;
                    Ok(Runtime::Xdp(xdp))
                } else {
                    Err(anyhow!(
                        r#"The [xdp] section must be present if core.kind = "xdp""#
                    ))
                }
            }
            "io_uring" => {
                // TODO: Add support
                Err(anyhow!("core.kind io_uring is currently not supported"))
            }
            _ => Err(anyhow!(
                "Invalid core.kind: invalid core type. Should be xdp or io_uring"
            )),
        };
    }

    fn create_generators(
        cfg: &app::config::QuicGenerator,
        cnt_gens: usize,
        origins: &[core::Origin],
    ) -> anyhow::Result<Vec<core::QuicGenerator>> {
        let rngs = cfg.bind_port_range.split_into_n(cnt_gens).ok_or_else(|| {
            anyhow!(
                "Can't split port range {} into {} sub-ranges",
                cfg.bind_port_range,
                cnt_gens,
            )
        })?;
        let mut ret = Vec::with_capacity(cnt_gens);
        for rng in rngs {
            let g = core::QuicGenerator::new(origins, cfg.bind_addr4, cfg.bind_addr6, rng)?;
            ret.push(g);
        }
        Ok(ret)
    }

    pub fn run(self) -> anyhow::Result<()> {
        let logger = &self.logger;
        let sig_sub = &self.sig_sub;
        let runtime = self.runtime;
        let generators = self.generators;
        //let xdp_core = &mut self.core;
        thread::scope(|s| {
            let mut runners = vec![];
            runners.reserve_exact(3);
            runners.push(Self::spawn_thread(s, "viorn-logger".into(), || {
                logger.run()
            }));
            // TODO: Implement .await later to integrate it with the rest of the system
            runners.push(Self::spawn_thread(s, "viorn-stopper".into(), || {
                let _ = sig_sub.wait();
                logger.stop();
            }));
            match runtime {
                Runtime::Xdp(instances) => {
                    assert!(instances.len() == generators.len());
                    for (i, g) in iter::zip(instances, generators) {
                        runners.push(Self::spawn_thread(s, "viorn-runner".into(), move || {
                            Self::client_loop(logger, i, g)
                            // TODO
                            //lid::log_info!(logger, "This is thread{}\n", i);
                        }));
                    }
                }
                Runtime::IoUring(_) => unreachable!(),
            }
        });
        Ok(())
    }

    fn client_loop(_log: &log::Logger, _runtime: core::Xdp, _gen: core::QuicGenerator) {
        /*
        // TODO: Move these values to Config once the packet path is wired up.
        const SERVER_NAME: &str = "example.com";
        const LOCAL_ADDR: SocketAddr =
            SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0);
        const PEER_ADDR: SocketAddr =
            SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 4433);
        const MAX_PACKET_SIZE: usize = 1350;

        let scid = quiche::ConnectionId::from_ref(b"viorn-client-001");
        let mut config = quiche::Config::new(quiche::PROTOCOL_VERSION)?;
        config.verify_peer(false);
        config.set_application_protos(&[b"h3"])?;

        let mut conn =
            quiche::connect(Some(SERVER_NAME), &scid, LOCAL_ADDR, PEER_ADDR, &mut config)?;

        let mut packet = [0u8; MAX_PACKET_SIZE];

        loop {
            // Drain all QUIC packets currently ready to send.
            loop {
                match conn.send(&mut packet) {
                    Ok((written, send_info)) => {
                        xdp.send_packet(&packet[..written], send_info)?;
                    }
                    Err(quiche::Error::Done) => break,
                    Err(err) => return Err(err.into()),
                }
            }

            // The placeholder XDP receive method currently returns None.
            let Some((mut received, recv_info)) = xdp.recv_packet() else {
                break;
            };

            conn.recv(&mut received, recv_info)?;

            if conn.is_established() {
                break;
            }
        }
        */
    }

    fn spawn_thread<'scope, 'env, F>(
        scope: &'scope thread::Scope<'scope, 'env>,
        name: String,
        func: F,
    ) -> std::io::Result<thread::ScopedJoinHandle<'scope, ()>>
    where
        F: FnOnce() + Send + 'scope,
    {
        thread::Builder::new().name(name).spawn_scoped(scope, func)
    }
}
