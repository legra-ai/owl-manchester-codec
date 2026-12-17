use std::{fmt::Write, path::PathBuf};

use crate::measure::Measurement;

/// The machine-readable table named by `BENCH_RESULTS`, read by
/// `scripts/competitor_watch.py`.
pub struct ResultsTable {
    path: PathBuf,
    text: String,
}

impl ResultsTable {
    const HEADER: &str = "operation\tsubject\tside\tnanos\tpeak_bytes\n";

    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("BENCH_RESULTS")?;
        Some(Self {
            path: PathBuf::from(path),
            text: Self::HEADER.to_owned(),
        })
    }

    pub fn add(&mut self, measurement: &Measurement) {
        let subject = measurement.subject();
        writeln!(
            self.text,
            "{}\t{}\t{}\t{}\t{}",
            subject.operation().as_str(),
            subject.name(),
            subject.side().as_str(),
            measurement.nanos(),
            measurement.peak_bytes(),
        )
        .expect("writing to a String");
    }

    pub fn save(self) {
        std::fs::write(&self.path, self.text).expect("BENCH_RESULTS is writable");
    }
}
