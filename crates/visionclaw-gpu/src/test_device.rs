//! The CUDA device of a GPU test, or the reason there is none.
//!
//! `cargo test` reports a test that returns early as passed and hides what it printed. So on a
//! machine that is there to test the GPU, a skipped test has to fail. The one reason to skip is that
//! this process sees no driver or no device; kernels that do not load, an engine that cannot be
//! built or a card without memory are failures everywhere.
//!
//! - `VISIONCLAW_GPU_TESTS_REQUIRED=1`: no device is a failure.
//! - `VISIONCLAW_EXPECT_PCI_BUS` (decimal or `0x` hex): the same, and the tests refuse any other card.
//!   Set `CUDA_DEVICE_ORDER=PCI_BUS_ID` so that `CUDA_VISIBLE_DEVICES` counts as `nvidia-smi` does.

use cust::context::Context;
use cust::device::{Device, DeviceAttribute};
use cust::CudaFlags;

/// A context on the first visible device. `None`, after printing `SKIPPED`, if there is no device and
/// none is demanded. Drop it after everything made under it.
///
/// # Panics
/// If a device is demanded and missing, if it is not the one expected, or if it does not start.
pub fn context(test: &str) -> Option<Context> {
    let demanded = Demand::from_env();
    if let Err(why) = present() {
        assert!(!demanded.device, "{test}: {why}, but a GPU is required");
        eprintln!("SKIPPED {test}: {why}");
        return None;
    }
    let device = Device::get_device(0).expect("device 0");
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

fn present() -> Result<(), String> {
    cust::init(CudaFlags::empty()).map_err(|e| format!("CUDA does not start ({e})"))?;
    match Device::num_devices() {
        Ok(0) => Err("no CUDA device visible".into()),
        Ok(_) => Ok(()),
        Err(e) => Err(format!("CUDA devices cannot be counted ({e})")),
    }
}

/// What the environment asks of the GPU tests.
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
        )
    }

    fn of(required: Option<&str>, bus: Option<&str>) -> Self {
        let bus = bus.map(|text| {
            let text = text.trim();
            let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
            hex.map_or_else(|| text.parse(), |hex| i32::from_str_radix(hex, 16))
                .expect("VISIONCLAW_EXPECT_PCI_BUS must be an integer")
        });
        Self {
            device: bus.is_some() || required == Some("1"),
            bus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_variable_demands_a_device() {
        let demand = |device, bus| Demand { device, bus };
        assert_eq!(Demand::of(None, None), demand(false, None));
        assert_eq!(Demand::of(Some("0"), None), demand(false, None));
        assert_eq!(Demand::of(Some("1"), None), demand(true, None));
        assert_eq!(Demand::of(None, Some("0x41")), demand(true, Some(65)));
        assert_eq!(Demand::of(Some("0"), Some(" 1 ")), demand(true, Some(1)));
    }

    #[test]
    #[should_panic(expected = "must be an integer")]
    fn a_bus_that_is_no_number_is_not_ignored() {
        Demand::of(None, Some("first"));
    }

    /// The test binary runs itself without a visible device, once with and once without the demand.
    #[test]
    fn without_a_device_a_test_fails_if_one_is_required() {
        if std::env::var_os("TEST_DEVICE_PROBE").is_some() {
            assert!(context("probe").is_none());
            return;
        }
        let passes = |required: &str| {
            let name = "test_device::tests::without_a_device_a_test_fails_if_one_is_required";
            std::process::Command::new(std::env::current_exe().expect("this binary"))
                .args(["--exact", name])
                .env("TEST_DEVICE_PROBE", "1")
                .env("CUDA_VISIBLE_DEVICES", "")
                .env("VISIONCLAW_GPU_TESTS_REQUIRED", required)
                .env_remove("VISIONCLAW_EXPECT_PCI_BUS")
                .output()
                .expect("run")
                .status
                .success()
        };
        assert!(passes("0"));
        assert!(!passes("1"));
    }
}
