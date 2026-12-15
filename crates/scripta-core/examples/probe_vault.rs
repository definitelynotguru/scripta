use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("vault path");
    let mut vault = scripta_core::Vault::open(std::path::Path::new(&path)).expect("open");
    println!("snippets: {}", vault.snippets().len());

    // cost of publishing a fresh snapshot: deep-clone the live vault.
    for round in 0..3 {
        let start = Instant::now();
        let snapshot = vault.snippets().to_vec();
        let elapsed = start.elapsed();
        let bytes: usize = snapshot
            .iter()
            .flat_map(|s| s.fragments.iter())
            .map(|f| f.value.len())
            .sum();
        println!(
            "snapshot clone round {round}: {elapsed:?} over ~{:.1} MB of fragment content",
            bytes as f64 / 1_048_576.0
        );
        std::hint::black_box(snapshot);
    }

    // comparison: full rescan from disk (what the API does per request today)
    let start = Instant::now();
    let _rescan = scripta_core::Vault::open(std::path::Path::new(&path)).expect("rescan");
    println!("disk rescan: {:?}", start.elapsed());
}
