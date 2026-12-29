//! The runner of `PROTOCOL.md` section 12, on small synthetic vaults and local
//! git repositories.

mod git;
mod rehearsal;
mod trace;

use std::path::Path;

use coanalysis::run::synthetic;
use coanalysis::run::{Design, Freeze, Ledger, Private, Remote, Subject};
use coanalysis::synth::{Size, Spec};

/// A small wording vault: it has gaps, names and links.
fn vault(dir: &Path) {
    synthetic::write(&Spec::wording_only(Size::Small), dir).unwrap();
}

fn subject(dir: &Path) -> Subject {
    Subject::rehearsal(dir, Design::small()).unwrap()
}

fn ledger<R: Remote>(remote: R, subject: &Subject) -> Ledger<R> {
    Ledger::new(remote, Freeze::compute(subject.digest()).unwrap())
}

fn private(dir: &Path) -> Private {
    Private::open(dir, None).unwrap()
}
