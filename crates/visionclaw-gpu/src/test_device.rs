//! The CUDA device of a GPU test, opened only in a run that asks for it.
//!
//! `cargo test` reports a test that returns early as passed and hides what it printed. So a run
//! that asks for the GPU has it or fails, whatever the reason; and any other run leaves the card of
//! the machine alone, which somebody else may be using. One of these asks:
//!
//! - `VISIONCLAW_GPU_TESTS_REQUIRED=1`.
//! - `VISIONCLAW_EXPECT_PCI_BUS` (decimal or `0x` hex): and the tests refuse any other card. Set
//!   `CUDA_DEVICE_ORDER=PCI_BUS_ID` so that `CUDA_VISIBLE_DEVICES` counts as `nvidia-smi` does.
//! - `--ignored` or `--include-ignored` to the test binary, as most GPU tests are `#[ignore]`d.

use cust::context::Context;
use cust::device::{Device, DeviceAttribute};
use cust::CudaFlags;

/// A context on the first visible device. `None`, after printing `SKIPPED`, if the run does not ask
/// for the GPU. Drop it after everything made under it.
///
/// # Panics
/// If the run asks for a device and there is none, it is not the one expected or it does not start.
pub fn context(test: &str) -> Option<Context> {
    let demanded = Demand::from_env();
    if !demanded.device {
        eprintln!("SKIPPED {test}: this run does not ask for the GPU (see `test_device`)");
        return None;
    }
    cust::init(CudaFlags::empty())
        .unwrap_or_else(|e| panic!("{test}: a GPU is required, but CUDA does not start: {e}"));
    let device = Device::get_device(0)
        .unwrap_or_else(|e| panic!("{test}: a GPU is required, but none is visible: {e}"));
    let name = device.name().expect("device name");
    let bus = device
        .get_attribute(DeviceAttribute::PciBusId)
        .expect("PCI bus id");
    if let Some(want) = demanded.bus {
        assert_eq!(
            want, bus,
            "{test}: refusing to run on {name} (PCI bus 0x{bus:02X})"
        );
    }
    let context =
        cust::quick_init().unwrap_or_else(|e| panic!("{test}: no context on {name}: {e}"));
    // `scripts/gpu-physics-gate.sh` counts these lines: this test has the device it asked for.
    println!("{test}: device {name} (PCI bus 0x{bus:02X})");
    Some(context)
}

/// Whether this run asks for the GPU. A test that finds none has to fail then.
pub fn asked_for() -> bool {
    Demand::from_env().device
}

/// For a test that starts a whole server, whose GPU engine opens the card by itself: hide the card
/// from this process, unless the run asks for the GPU. Call it before the server starts, as CUDA
/// reads the variable once. The server then does what it does on a machine without a GPU.
pub fn hide_unless_asked_for(test: &str) {
    if !asked_for() {
        std::env::set_var("CUDA_VISIBLE_DEVICES", "");
        eprintln!("{test}: no card for the server, as this run does not ask for the GPU");
    }
}

/// What a run asks of the GPU tests.
#[derive(Debug, PartialEq)]
struct Demand {
    device: bool,
    bus: Option<i32>,
}

impl Demand {
    fn from_env() -> Self {
        let read = |name| std::env::var(name).ok();
        Self::of(
            read("VISIONCLAW_GPU_TESTS_REQUIRED").as_deref(),
            read("VISIONCLAW_EXPECT_PCI_BUS").as_deref(),
            std::env::args().any(|arg| arg == "--ignored" || arg == "--include-ignored"),
        )
    }

    fn of(required: Option<&str>, bus: Option<&str>, ignored: bool) -> Self {
        let bus = bus.map(|text| {
            let text = text.trim();
            let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
            hex.map_or_else(|| text.parse(), |hex| i32::from_str_radix(hex, 16))
                .expect("VISIONCLAW_EXPECT_PCI_BUS must be an integer")
        });
        Self {
            device: ignored || bus.is_some() || required == Some("1"),
            bus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_or_the_ignored_tests_ask_for_a_device() {
        let demand = |device, bus| Demand { device, bus };
        assert_eq!(Demand::of(None, None, false), demand(false, None));
        assert_eq!(Demand::of(Some("0"), None, false), demand(false, None));
        assert_eq!(Demand::of(Some("1"), None, false), demand(true, None));
        assert_eq!(Demand::of(None, None, true), demand(true, None));
        let on = |bus| Demand::of(Some("0"), Some(bus), false);
        assert_eq!(on("0x41"), demand(true, Some(65)));
        assert_eq!(on(" 1 "), demand(true, Some(1)));
    }

    #[test]
    #[should_panic(expected = "must be an integer")]
    fn a_bus_that_is_no_number_is_not_ignored() {
        Demand::of(None, Some("first"), false);
    }

    /// The test binary runs itself without a visible device, asking for one or not.
    #[test]
    fn without_a_device_a_test_fails_if_the_run_asks_for_one() {
        if std::env::var_os("TEST_DEVICE_PROBE").is_some() {
            assert!(context("probe").is_none());
            return;
        }
        let passes = |required: &str, more: &[&str]| {
            let name = "test_device::tests::without_a_device_a_test_fails_if_the_run_asks_for_one";
            std::process::Command::new(std::env::current_exe().expect("this binary"))
                .args(["--exact", name])
                .args(more)
                .env("TEST_DEVICE_PROBE", "1")
                .env("CUDA_VISIBLE_DEVICES", "")
                .env("VISIONCLAW_GPU_TESTS_REQUIRED", required)
                .env_remove("VISIONCLAW_EXPECT_PCI_BUS")
                .output()
                .expect("run")
                .status
                .success()
        };
        assert!(passes("0", &[]));
        assert!(!passes("1", &[]));
        assert!(!passes("0", &["--include-ignored"]));
    }
}
