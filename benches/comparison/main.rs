//! Reader and writer throughput and peak heap use against the Rust crates
//! that read Manchester syntax: horned-owl (nom reader and writer),
//! horned-pest (pest reader) and tree-sitter-owl-ms (syntax tree reader).
//!
//! Run with `cargo bench --bench comparison`. `BENCH_CLASSES` sets the size
//! of the generated ontology; without `--bench`, as under `cargo test`, a
//! small corpus runs as a smoke test. `BENCH_SUBJECT=<index>` runs only that
//! subject repeatedly, for a profiler. `BENCH_RESULTS=<path>` also writes
//! the measurements as a TSV table for `scripts/competitor_watch.py`.
//! Every run first asserts that all subjects read and write the same axioms.

mod c_heap;
mod corpus;
mod equivalence;
mod measure;
mod results;
mod subjects;
mod tree_sitter;

use c_heap::CHeap;
use equivalence::Equivalence;
use measure::{Measurement, PeakAllocator};
use results::ResultsTable;
use subjects::Subject;

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator::new();

fn main() {
    CHeap::install();
    let corpus = corpus::Corpus::from_env();
    println!(
        "corpus: {} classes, {} bytes, {} axioms",
        corpus.classes(),
        corpus.text().len(),
        Equivalence::assert(&corpus)
    );
    if let Some(subject) = Subject::from_env() {
        for _ in 0..10 {
            subject.run(&corpus);
        }
        return;
    }
    let mut results = ResultsTable::from_env();
    println!("{}", Measurement::HEADER);
    for subject in Subject::ALL {
        let measurement = Measurement::take(&ALLOCATOR, subject, &corpus);
        println!("{measurement}");
        if let Some(results) = results.as_mut() {
            results.add(&measurement);
        }
    }
    if let Some(results) = results {
        results.save();
    }
}
