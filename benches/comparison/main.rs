//! Reader and writer throughput and peak heap use against the Rust crates
//! that read Manchester syntax: horned-owl (nom reader and writer) and
//! horned-pest (pest reader).
//!
//! Run with `cargo bench --bench comparison`. `BENCH_CLASSES` sets the size
//! of the generated ontology; without `--bench`, as under `cargo test`, a
//! small corpus runs as a smoke test. `BENCH_SUBJECT=<index>` runs only that
//! subject repeatedly, for a profiler.

mod corpus;
mod measure;
mod subjects;

use measure::{Measurement, PeakAllocator};
use subjects::Subject;

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator::new();

fn main() {
    let corpus = corpus::Corpus::from_env();
    println!(
        "corpus: {} classes, {} bytes, {} axioms",
        corpus.classes(),
        corpus.text().len(),
        Subject::ManchesterCodecRead.run(&corpus)
    );
    if let Some(subject) = Subject::from_env() {
        for _ in 0..10 {
            subject.run(&corpus);
        }
        return;
    }
    println!("{}", Measurement::HEADER);
    for subject in Subject::ALL {
        println!("{}", Measurement::take(&ALLOCATOR, subject, &corpus));
    }
}
