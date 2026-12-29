//! Prints what the rough reading of `synth_support` sees in each full vault.
//! Run by hand: `cargo test --release --test synth_calibration -- --ignored
//! --nocapture`.

#[allow(dead_code)]
mod synth_support;

use std::time::Instant;

use coanalysis::seeds::Seeds;
use coanalysis::synth::{self, Size, Spec};
use synth_support::{build, Level, Reading};

#[test]
#[ignore = "calibration report over full vaults, run by hand"]
fn report() {
    let size = if std::env::var_os("SYNTH_SMALL").is_some() {
        Size::Small
    } else {
        Size::Full
    };
    for spec in [
        Spec::no_signal(size),
        Spec::planted(size),
        Spec::below_delta(size),
        Spec::wording_only(size),
        Spec::wording_follow_on(size),
        Spec::tool_trace_links(size),
        Spec::tool_trace_text(size),
        Spec::ordinary_abbreviation(size),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let start = Instant::now();
        synth::write(&spec, scratch.path(), &Seeds::default()).unwrap();
        let written = start.elapsed();
        drop(scratch);
        let vault = build(&spec);
        let reading = Reading::new(&vault);
        for level in [Level::L0, Level::L3] {
            let a = reading.auc(10_000.min(vault.truth.links.len() / 3), level);
            println!(
                "{:?} {}: NL {:.3} SN {:.3} NM {:.3} KW {:.3} TS {:.3} (written in {written:.2?})",
                spec.kind,
                if level == Level::L0 { "L0" } else { "L3" },
                a.nl,
                a.sn,
                a.nm,
                a.kw,
                a.ts,
            );
        }
    }
}
