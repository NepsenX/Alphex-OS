# alphex-rtc

Safe, dependency-free CMOS real-time-clock (MC146818 / PC-compatible) register
decoder, built as a `no_std` rlib for the `kernel/alphex-boot` image.

## Scope

- Pure decoding only: no port I/O and no `unsafe` (`#![forbid(unsafe_code)]`).
- `CmosRegisters` models the raw register snapshot (seconds, minutes, hours,
  weekday, day, month, year, status A/B, optional century register).
- Decodes BCD or binary fields, 12-hour (with PM bit) or 24-hour mode,
  rejects invalid BCD nibbles, out-of-range fields, `SET` snapshots, invalid
  calendar dates, and years outside `1970..=9999`.
- Uses the century register when valid (`use_century = true`) and supports a
  2000-based fallback when no usable century is present.
- Converts a validated `DateTime` to UTC Unix seconds and builds the 16-byte
  native ABI v1 `clock(Realtime)` record.

## Wiring

`kernel/alphex-boot` reads CMOS registers through ports `0x70`/`0x71`, waits
(bounded) for update-in-progress to clear, retries on `SET`/UIP, and calls
this crate from its `clock` syscall `Realtime` path. The kernel also reads and
decodes the RTC once during boot and fails closed (`ALPHEX_KERNEL_PANIC`) if no
valid date-time can be produced.

## Limits

- No port I/O, NMI masking, RTC periodic/alarm interrupts, timezone/DST, NTP
  synchronization, or cross-core locking.
- No leap-second handling; Unix conversion treats days as 86,400 seconds.
- Host tests cover decoding/calendar/range cases; the ring-3 `Realtime` return
  path is not separately traced by the boot checker (boot exercises the CMOS
  read/decode path).

## Verification

```bash
/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  --edition=2024 --test --crate-name test_alphex_rtc -D warnings \
  crates/alphex-rtc/src/lib.rs -o /tmp/rtc-tests/alphex_rtc
/tmp/rtc-tests/alphex_rtc
```

14 tests pass, 0 failed.
