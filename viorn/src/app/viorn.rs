use super::config::Config;
use crate::core;
use anyhow::{anyhow, Context};
use std::path::Path;
use std::thread;

const LOG_QUEUE_SIZE: usize = 1024;
const MAX_REM_FILE_SIZE: u64 = 100 * 1024 * 1024u64;

pub struct Viorn {
    core: core::Xdp,
    logger: lid::log::Logger,
    sig_sub: lid::signal::Subscriber,
    queues: Vec<u32>,
}

impl Viorn {
    pub fn new<P: AsRef<Path>>(config_path: P) -> anyhow::Result<Viorn> {
        use lid::signal;
        let sig_sub = signal::subscribe(&[signal::SIGINT, signal::SIGTERM])?;
        let config = std::fs::read_to_string(&config_path)
            .with_context(|| format!("Failed to read config {}", config_path.as_ref().display()))
            .and_then(|config_data| Config::load(&config_data))?;
        let log_level = config
            .logging
            .log_level
            .parse()
            .map_err(anyhow::Error::msg)?;
        let max_file_size = config.logging.max_size_mb as u64 * 1024 * 1024;
        let rem_file_size = std::cmp::min(MAX_REM_FILE_SIZE, (5 * max_file_size) / 100);
        let sliding_log = lid::log::SlidingLogFile::open(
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
        let logger = lid::log::Logger::new(
            log_level,
            LOG_QUEUE_SIZE,
            [Box::new(sliding_log) as Box<dyn lid::log::LogSink>],
        );

        let (kind, device, xdp_prog) = Self::parse_core_kind(&config.core.kind)?;
        if kind != "xdp" {
            return Err(anyhow!(
                "core.kind different than xdp is currently not supported"
            ));
        }
        let num_queues = 1; // TODO
        let core = core::Xdp::new(&device, &xdp_prog, num_queues)?;

        // let mut mem = [0u8; 1024];
        // let alloc = lid::alloc::BumpAllocator::with_upstream(&mut mem, std::alloc::System);
        // let _: Vec<i32, lid::alloc::BumpAllocator> = Vec::new_in(alloc);

        Ok(Viorn {
            core: core,
            logger: logger,
            sig_sub: sig_sub,
            queues: config.filter.queues,
        })
    }

    pub fn run(&mut self) -> anyhow::Result<()> {
        let logger = &self.logger;
        let sig_sub = &self.sig_sub;
        let cnt_runners = self.queues.len();
        thread::scope(|s| {
            let mut runners = vec![];
            runners.reserve_exact(cnt_runners + 2);
            runners.push(Self::spawn_thread(s, "viorn-logger".into(), || {
                logger.run()
            }));
            // TODO: Implement .await later to integrate it with the rest of the system
            runners.push(Self::spawn_thread(s, "viorn-stopper".into(), || {
                let _ = sig_sub.wait();
                logger.stop();
            }));
            for i in 0..cnt_runners {
                runners.push(Self::spawn_thread(s, "viorn-runner".into(), move || {
                    // TODO
                    lid::log_info!(logger, "This is thread{}\n", i);
                }));
            }
        });
        Ok(())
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

    fn parse_core_kind<'a>(core_kind_str: &'a str) -> anyhow::Result<(&'a str, &'a str, &'a str)> {
        let mut parts = core_kind_str.split(';');

        let kind = parts
            .next()
            .context("Invalid core.kind: missing core type xdp or io_uring")?
            .trim();
        return match kind {
            "xdp" => {
                let err = "Invalid core.kind: missing xdp;<device>;<ebpf_program_path>";
                let device = parts.next().context(err)?.trim();
                let program = parts.next().context(err)?.trim();
                if !device.is_empty() && !program.is_empty() {
                    Ok((kind, device, program))
                } else {
                    Err(anyhow!(err))
                }
            }
            "io_uring" => {
                if parts.next().is_none() {
                    Ok((kind, "", ""))
                } else {
                    Err(anyhow!(
                        "Invalid core.kind: io_uring shouldn't have additional properties"
                    ))
                }
            }
            _ => Err(anyhow!(
                "Invalid core.kind: invalid core type. Should be xdp or io_uring"
            )),
        };
    }
}
