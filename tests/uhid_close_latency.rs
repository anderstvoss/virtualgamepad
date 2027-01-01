//! Opt-in measurements of synchronous UHID teardown through the root API.
//!
//! Run on an isolated Linux host with writable `/dev/uhid`; see
//! `reviews/uhid-close-latency-audit.md`. Set `VG_CLOSE_LATENCY_RUNS` (default
//! 10) to repeat each case more often when hunting rare multi-second tails.
#![cfg(target_os = "linux")]

use std::{
    collections::BTreeSet,
    fs, io,
    path::Path,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use virtualgamepad::{ControllerStatus, CreationOptions, RealizationId};

const HID_DEVICES: &str = "/sys/bus/hid/devices";
const DEFAULT_RUNS: u32 = 10;
const SLOW: Duration = Duration::from_secs(1);
const CASES: [(&str, Duration); 3] = [
    ("immediate", Duration::ZERO),
    ("idle-5ms", Duration::from_millis(5)),
    ("serviced-1s", Duration::from_secs(1)),
];

fn runs() -> u32 {
    std::env::var("VG_CLOSE_LATENCY_RUNS").map_or(DEFAULT_RUNS, |value| {
        value
            .parse()
            .ok()
            .filter(|runs| *runs > 0)
            .expect("VG_CLOSE_LATENCY_RUNS must be a positive integer")
    })
}

/// Print `min / median / max` in ms and the count at or above one second.
fn summarize(family: &str, transport: &str, case: &str, operation: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
    let mid = samples.len() / 2;
    let median = if samples.len().is_multiple_of(2) {
        f64::midpoint(ms(samples[mid - 1]), ms(samples[mid]))
    } else {
        ms(samples[mid])
    };
    let slow = samples.iter().filter(|sample| **sample >= SLOW).count();
    println!(
        "SUMMARY {family},{transport},{case},{operation},{},{:.3},{median:.3},{:.3},{slow}",
        samples.len(),
        ms(samples[0]),
        ms(samples[samples.len() - 1]),
    );
}

fn hid_devices() -> io::Result<BTreeSet<String>> {
    fs::read_dir(HID_DEVICES)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

fn owned_driver(physical: &str) -> Option<String> {
    for entry in fs::read_dir(HID_DEVICES).unwrap() {
        let path = entry.unwrap().path();
        if fs::read_to_string(path.join("uevent")).is_ok_and(|text| {
            text.lines()
                .any(|line| line.strip_prefix("HID_PHYS=") == Some(physical))
        }) {
            return fs::read_link(path.join("driver")).ok().and_then(|driver| {
                driver
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            });
        }
    }
    None
}

fn assert_no_new_uhid(before: &BTreeSet<String>, case: &str, operation: &str) {
    let after = hid_devices().unwrap();
    for device in after.difference(before) {
        let path = Path::new(HID_DEVICES).join(device);
        assert!(
            !fs::canonicalize(path)
                .is_ok_and(|path| path.starts_with("/sys/devices/virtual/misc/uhid")),
            "unexpected virtual UHID device after {case}/{operation}: {device}"
        );
    }
}

macro_rules! measure {
    ($before:expr, $runs:expr, $family:literal, $create:ident, $transport:literal, $realization:ident) => {{
        for (case, duration) in CASES {
            for drop_only in [false, true] {
                let mut bound_drivers = BTreeSet::new();
                let mut samples = Vec::new();
                for run in 1..=$runs {
                    let options = CreationOptions::new(RealizationId::$realization);
                    let mut controller = virtualgamepad::$create(options, Default::default())
                        .expect(concat!($family, " ", $transport));
                    let driver = match case {
                        "immediate" => None,
                        "idle-5ms" => {
                            thread::sleep(duration);
                            None
                        }
                        _ => {
                            let deadline = Instant::now() + duration;
                            while Instant::now() < deadline {
                                controller.service(&mut |_| {}).unwrap();
                                thread::sleep(Duration::from_millis(1));
                            }
                            let physical = controller.association().components()[0]
                                .requested_physical_path()
                                .unwrap();
                            owned_driver(physical)
                        }
                    };
                    let start = Instant::now();
                    let latency = if drop_only {
                        drop(controller);
                        start.elapsed()
                    } else {
                        controller.close();
                        let latency = start.elapsed();
                        assert_eq!(controller.diagnostics().status(), ControllerStatus::Closed);
                        assert!(
                            controller.diagnostics().last_error().is_none(),
                            "{:?}",
                            controller.diagnostics()
                        );
                        controller.close();
                        latency
                    };
                    if let Some(driver) = &driver {
                        bound_drivers.insert(driver.clone());
                    }
                    samples.push(latency);
                    let operation = if drop_only { "drop" } else { "close" };
                    let driver = driver.as_deref().unwrap_or("-");
                    let ended = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_nanos();
                    println!(
                        "{},{},{case},{operation},{run},{},{driver},{ended}",
                        $family,
                        $transport,
                        latency.as_nanos()
                    );
                    assert_no_new_uhid($before, case, operation);
                }
                let operation = if drop_only { "drop" } else { "close" };
                summarize($family, $transport, case, operation, &mut samples);
                if case == "serviced-1s" {
                    assert!(
                        !bound_drivers.is_empty(),
                        "no bound driver for {} {}",
                        $family,
                        $transport
                    );
                }
            }
        }
    }};
}

#[test]
#[ignore = "requires an isolated Linux host with writable /dev/uhid and mounted HID sysfs"]
fn uhid_close_latency() {
    let runs = runs();
    let before = hid_devices().unwrap();
    println!("HID_BEFORE {before:?}");
    println!("RUNS {runs}");
    println!("family,transport,case,operation,run,close_ns,driver_before_close,ended_unix_ns");
    println!("SUMMARY family,transport,case,operation,runs,min_ms,median_ms,max_ms,at_least_1s");

    measure!(
        &before,
        runs,
        "DualSense",
        create_dualsense,
        "usb",
        LINUX_UHID_USB
    );
    measure!(
        &before,
        runs,
        "DualSense",
        create_dualsense,
        "bluetooth",
        LINUX_UHID_BLUETOOTH
    );
    measure!(
        &before,
        runs,
        "DualShock 4",
        create_dualshock4,
        "usb",
        LINUX_UHID_USB
    );
    measure!(
        &before,
        runs,
        "DualShock 4",
        create_dualshock4,
        "bluetooth",
        LINUX_UHID_BLUETOOTH
    );
    measure!(
        &before,
        runs,
        "Steam Controller 2026",
        create_steam_controller_2026,
        "usb",
        LINUX_UHID_USB
    );
    measure!(
        &before,
        runs,
        "Switch Pro",
        create_switch_pro,
        "usb",
        LINUX_UHID_USB
    );
    measure!(
        &before,
        runs,
        "Switch Pro",
        create_switch_pro,
        "bluetooth",
        LINUX_UHID_BLUETOOTH
    );
    measure!(
        &before,
        runs,
        "Wii Remote",
        create_wii_remote,
        "bluetooth",
        LINUX_UHID_BLUETOOTH
    );
    measure!(
        &before,
        runs,
        "Xbox Series",
        create_xbox_series,
        "bluetooth",
        LINUX_UHID_BLUETOOTH
    );
    measure!(
        &before,
        runs,
        "Xbox 360",
        create_xbox360,
        "usb",
        LINUX_UHID_USB
    );

    let after = hid_devices().unwrap();
    println!("HID_AFTER {after:?}");
    assert_eq!(after, before, "isolated host HID baseline changed");
}
