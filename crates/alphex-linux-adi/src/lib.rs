//! Linux ADI adapter: reads only public kernel telemetry interfaces.
//! No hardware registers, firmware settings, or privileged kernel memory are accessed.
use alphex_upup::{AdiProvider, AdiSnapshot, Observation, UnknownReason};
use std::io;

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    const PROVIDER_ID: [u8; 16] = *b"AlphexLinuxADI01";

    #[derive(Default)]
    pub struct LinuxAdiProvider {
        previous_cpu: Option<(u64, u64)>,
    }

    impl LinuxAdiProvider {
        pub fn snapshot_now(&mut self) -> io::Result<AdiSnapshot> {
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .min(u64::MAX as u128) as u64;
            self.snapshot(millis.max(1))
        }
    }

    impl AdiProvider for LinuxAdiProvider {
        type Error = io::Error;

        fn snapshot(&mut self, timestamp_ms: u64) -> Result<AdiSnapshot, Self::Error> {
            let cpu_text = fs::read_to_string("/proc/stat")?;
            let mem_text = fs::read_to_string("/proc/meminfo")?;
            let current_cpu = parse_cpu_stat(&cpu_text)?;
            let (total_bytes, available_bytes) = parse_meminfo(&mem_text)?;
            let cpu_load_permille = match self.previous_cpu.replace(current_cpu) {
                Some(previous) => cpu_delta_permille(previous, current_cpu)
                    .map(Observation::Value)
                    .unwrap_or(Observation::Unknown(UnknownReason::TemporarilyUnavailable)),
                None => Observation::Unknown(UnknownReason::TemporarilyUnavailable),
            };
            let frame = AdiSnapshot {
                provider_id: PROVIDER_ID,
                timestamp_ms,
                cpu_load_permille,
                memory_used_bytes: Observation::Value(total_bytes.saturating_sub(available_bytes)),
                memory_total_bytes: Observation::Value(total_bytes),
                storage_used_bytes: Observation::Unknown(UnknownReason::NotExposed),
                storage_total_bytes: Observation::Unknown(UnknownReason::NotExposed),
                gpu_load_permille: Observation::Unknown(UnknownReason::Unsupported),
            };
            frame.validate().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Linux telemetry failed ADI validation"))
        }
    }

    fn parse_cpu_stat(source: &str) -> io::Result<(u64, u64)> {
        let line = source.lines().find(|line| line.starts_with("cpu "))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "aggregate CPU row missing"))?;
        let values: Vec<u64> = line.split_whitespace().skip(1)
            .map(str::parse::<u64>)
            .collect::<Result<_, _>>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid CPU tick value"))?;
        if values.len() < 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "CPU row has too few fields"));
        }
        let total = values.iter().take(8).copied().fold(0_u64, u64::saturating_add);
        let idle = values[3].saturating_add(values.get(4).copied().unwrap_or(0));
        Ok((total, idle))
    }

    fn parse_meminfo(source: &str) -> io::Result<(u64, u64)> {
        let mut total_kib = None;
        let mut available_kib = None;
        for line in source.lines() {
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("MemTotal:") => total_kib = parts.next().and_then(|v| v.parse::<u64>().ok()),
                Some("MemAvailable:") => available_kib = parts.next().and_then(|v| v.parse::<u64>().ok()),
                _ => {}
            }
        }
        let total = total_kib.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "MemTotal missing"))?;
        let available = available_kib.unwrap_or(0).min(total);
        Ok((total.saturating_mul(1024), available.saturating_mul(1024)))
    }

    fn cpu_delta_permille(previous: (u64, u64), current: (u64, u64)) -> Option<u16> {
        let total_delta = current.0.checked_sub(previous.0)?;
        let idle_delta = current.1.checked_sub(previous.1)?;
        if total_delta == 0 { return None; }
        let busy = total_delta.saturating_sub(idle_delta.min(total_delta));
        Some(((busy as f64 / total_delta as f64) * 1000.0).round().clamp(0.0, 1000.0) as u16)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn cpu_ticks_are_parsed_without_reading_registers() {
            assert_eq!(parse_cpu_stat("cpu  10 2 3 40 5 0 0 0\n").unwrap(), (60, 45));
        }

        #[test]
        fn memory_is_converted_from_kib_to_bytes() {
            assert_eq!(parse_meminfo("MemTotal: 1000 kB\nMemAvailable: 250 kB\n").unwrap(), (1_024_000, 256_000));
        }

        #[test]
        fn cpu_delta_is_bounded() {
            assert_eq!(cpu_delta_permille((100, 50), (200, 100)), Some(500));
            assert_eq!(cpu_delta_permille((100, 50), (100, 50)), None);
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;

    #[derive(Default)]
    pub struct LinuxAdiProvider;

    impl LinuxAdiProvider {
        pub fn snapshot_now(&mut self) -> io::Result<AdiSnapshot> {
            self.snapshot(1)
        }
    }

    impl AdiProvider for LinuxAdiProvider {
        type Error = io::Error;

        fn snapshot(&mut self, timestamp_ms: u64) -> Result<AdiSnapshot, Self::Error> {
            Ok(AdiSnapshot {
                provider_id: *b"AlphexNoLinuxADI",
                timestamp_ms,
                cpu_load_permille: Observation::Unknown(UnknownReason::Unsupported),
                memory_used_bytes: Observation::Unknown(UnknownReason::Unsupported),
                memory_total_bytes: Observation::Unknown(UnknownReason::Unsupported),
                storage_used_bytes: Observation::Unknown(UnknownReason::Unsupported),
                storage_total_bytes: Observation::Unknown(UnknownReason::Unsupported),
                gpu_load_permille: Observation::Unknown(UnknownReason::Unsupported),
            })
        }
    }
}

pub use platform::LinuxAdiProvider;
