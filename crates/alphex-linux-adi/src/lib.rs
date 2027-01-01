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

    fn parse_decimal_u64(token: &str) -> Option<u64> {
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        token.parse::<u64>().ok()
    }

    fn parse_mem_field(value: Option<&str>, name: &str) -> io::Result<u64> {
        value.and_then(parse_decimal_u64).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, format!("invalid {name} value"))
        })
    }

    fn parse_cpu_stat(source: &str) -> io::Result<(u64, u64)> {
        let line = source.lines()
            .find(|line| line.split_whitespace().next() == Some("cpu"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "aggregate CPU row missing"))?;
        let values: Vec<u64> = line.split_whitespace().skip(1)
            .map(|token| parse_decimal_u64(token).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid CPU tick value")
            }))
            .collect::<io::Result<_>>()?;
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
        let mut free_kib = None;
        let mut buffers_kib = None;
        let mut cached_kib = None;
        for line in source.lines() {
            let mut parts = line.split_whitespace();
            let value = parts.next();
            let raw = parts.next();
            match value {
                Some("MemTotal:") => total_kib = Some(parse_mem_field(raw, "MemTotal")?),
                Some("MemAvailable:") => available_kib = Some(parse_mem_field(raw, "MemAvailable")?),
                Some("MemFree:") => free_kib = Some(parse_mem_field(raw, "MemFree")?),
                Some("Buffers:") => buffers_kib = Some(parse_mem_field(raw, "Buffers")?),
                Some("Cached:") => cached_kib = Some(parse_mem_field(raw, "Cached")?),
                _ => {}
            }
        }
        let total_kib = total_kib.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "MemTotal missing"))?;
        let available_kib = match available_kib {
            Some(value) => value,
            None => {
                let mut sum = 0_u64;
                let mut seen = false;
                for value in [free_kib, buffers_kib, cached_kib].into_iter().flatten() {
                    seen = true;
                    sum = sum.saturating_add(value);
                }
                if !seen {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "MemAvailable missing"));
                }
                sum.min(total_kib)
            }
        };
        let available = available_kib.min(total_kib);
        Ok((total_kib.saturating_mul(1024), available.saturating_mul(1024)))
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

        #[test]
        fn hostile_cpu_rows_are_rejected() {
            assert!(parse_cpu_stat("").is_err());
            assert!(parse_cpu_stat("cpu0 1 2 3 4\n").is_err());
            assert!(parse_cpu_stat("cpu 1 2 3\n").is_err());
            assert!(parse_cpu_stat("cpu 1 2 3 nope\n").is_err());
            assert!(parse_cpu_stat("cpu 1 2 3 -4\n").is_err());
            assert!(parse_cpu_stat("cpu 1 2 3 +4\n").is_err());
        }

        #[test]
        fn cpu_rows_accept_tabs_and_saturate_huge_ticks() {
            assert_eq!(parse_cpu_stat("cpu\t10 2 3 40 5 0 0 0\n").unwrap(), (60, 45));
            let (total, idle) = parse_cpu_stat("cpu 18446744073709551615 1 1 1\n").unwrap();
            assert_eq!(total, u64::MAX);
            assert_eq!(idle, 1);
            let (_, idle) = parse_cpu_stat("cpu 0 0 0 18446744073709551615 18446744073709551615\n").unwrap();
            assert_eq!(idle, u64::MAX);
        }

        #[test]
        fn cpu_delta_handles_reset_and_inconsistent_idle() {
            assert_eq!(cpu_delta_permille((200, 100), (100, 50)), None);
            assert_eq!(cpu_delta_permille((200, 100), (300, 50)), None);
            assert_eq!(cpu_delta_permille((100, 90), (200, 195)), Some(0));
            assert_eq!(cpu_delta_permille((100, 0), (200, 0)), Some(1000));
            assert_eq!(cpu_delta_permille((100, 50), (100, 60)), None);
        }

        #[test]
        fn memory_fallbacks_and_invalid_values() {
            assert_eq!(
                parse_meminfo("MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 100 kB\n").unwrap(),
                (1_024_000, 256_000)
            );
            assert!(parse_meminfo("MemTotal: 1000 kB\n").is_err());
            assert!(parse_meminfo("MemAvailable: 250 kB\n").is_err());
            assert!(parse_meminfo("MemTotal: nope\nMemAvailable: 250 kB\n").is_err());
            assert!(parse_meminfo("MemTotal: 1000 kB\nMemAvailable: nope\n").is_err());
            assert!(parse_meminfo("MemTotal: -1 kB\nMemAvailable: 1 kB\n").is_err());
            assert_eq!(
                parse_meminfo("MemTotal: 1000 kB\nMemAvailable: 2000 kB\n").unwrap(),
                (1_024_000, 1_024_000)
            );
            assert_eq!(
                parse_meminfo("MemTotal: 18446744073709551615 kB\nMemAvailable: 18446744073709551615 kB\n").unwrap(),
                (u64::MAX, u64::MAX)
            );
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Default)]
    pub struct LinuxAdiProvider;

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
            let frame = AdiSnapshot {
                provider_id: *b"AlphexNoLinuxADI",
                timestamp_ms,
                cpu_load_permille: Observation::Unknown(UnknownReason::Unsupported),
                memory_used_bytes: Observation::Unknown(UnknownReason::Unsupported),
                memory_total_bytes: Observation::Unknown(UnknownReason::Unsupported),
                storage_used_bytes: Observation::Unknown(UnknownReason::Unsupported),
                storage_total_bytes: Observation::Unknown(UnknownReason::Unsupported),
                gpu_load_permille: Observation::Unknown(UnknownReason::Unsupported),
            };
            frame.validate().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Linux telemetry failed ADI validation"))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn fallback_rejects_zero_timestamp_and_preserves_unknown() {
            let mut provider = LinuxAdiProvider;
            let error = provider.snapshot(0).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            let frame = provider.snapshot(1).unwrap();
            assert_eq!(frame.cpu_load_permille, Observation::Unknown(UnknownReason::Unsupported));
            assert!(provider.snapshot_now().is_ok());
        }
    }
}

pub use platform::LinuxAdiProvider;
