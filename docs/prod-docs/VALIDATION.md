# DataTrace Phase 1 validation

## Verified on 9 November 2026

- Rust 1.99.1, Cargo 1.99.1, stable x64 MSVC toolchain; existing Visual Studio Build Tools 2019 and Windows SDK.
- `cargo build --offline --locked` succeeds.
- `cargo test --offline --locked`: all six tests passed, covering arithmetic/reset handling, disappearing interfaces, read-failure recovery, reconnect state transitions, identity changes, sleep-sized gaps, clock reversal, and CLI validation.
- The diagnostic runs within the restricted session without administrator elevation. Dependency fetching and compilation used an unrestricted execution context to access the user toolchain/cache and network.
- Adapter enumeration includes physical, virtual, filter, loopback, inactive, and tunnel interfaces. Wi-Fi (Realtek RTL8822CE, interface index 11) was operationally up and the IPv4 default-route candidate at the time of testing.
- Repeated reads produced nonnegative received/sent deltas. A nonexistent interface index printed an explicit missing-interface message without selecting another adapter. `--interval 0` returned exit code 2.

## Controlled download

During 15 samples at a one-second interval on interface 11, a separate curl process downloaded exactly 131,072 bytes using an HTTP range request to the official Rust installer server. DataTrace itself did not initiate the transfer.

The recorded UTC window was `2026-11-09T18:08:13.467Z` to `2026-11-09T18:08:27.643Z`:

- Received counter: 478,042,494 to 478,244,217 bytes (201,723-byte increase).
- Sent counter: 98,855,425 to 98,950,824 bytes (95,399-byte increase).
- Received deltas included 50,585 bytes and 95,866 bytes in consecutive intervals during the download.

This confirms that interface counters increase during a known transfer. The additional bytes include background traffic and protocol overhead; the run does not prove exact transfer attribution or payload reconciliation. Sent traffic was observed, but this was not a controlled upload experiment.

Raw diagnostic output is in `target/validation/controlled-download.log` (ignored build output, not a permanent history feature).

## Manual checks still required

The user also supplied a terminal run from `2026-11-09T19:28:54.492Z` to `2026-11-09T19:29:40.958Z`. Sixteen samples kept Wi-Fi/interface 11 up, with 1,491,621 received bytes and 908,281 sent bytes between the first and last counters. This supports normal interactive sampling; the output does not establish a controlled upload, reconnect, or sleep/resume test.

1. **Download:** run `cargo run --locked -- --interval 2 --interface 11`, replacing the index if enumeration changes. Note a baseline, download a file of known size, and compare the received increase with payload size while accounting for background traffic and overhead.
2. **Upload:** upload a known-size test file to a destination you control while monitoring the same adapter. Confirm sent counters rise. Record payload size, time window, and observed delta separately from background traffic.
3. **Reconnect:** keep monitoring, disconnect Wi-Fi for longer than the polling interval, then reconnect. Expect a baseline instead of a delta across observed down/up states or disappearance. Do this locally when interrupting connectivity is acceptable.
4. **Sleep/resume:** leave monitoring active, sleep for more than three polling intervals, and resume. Expect a fresh baseline followed by normal deltas. A short sleep entirely within the gap threshold may not be distinguished from a normal interval.
5. **Restart:** stop and restart the CLI. The first sample must establish a new baseline. This phase does not persist history across runs.

No adapter settings were changed, no device was suspended, and no controlled upload was performed during the automated session. Physical reconnect and sleep/resume behaviour remain unverified. Unit tests simulate their relevant data transitions.

## Next milestone

Complete the outstanding device checks. Windows application attribution is evaluated separately; see [ATTRIBUTION.md](ATTRIBUTION.md) for the preflight evidence and outstanding comparisons. Native desktop UI and timestamped SQLite persistence are now implemented on `ui`; see [DESKTOP.md](DESKTOP.md). Adapter counters make no per-app claims.
